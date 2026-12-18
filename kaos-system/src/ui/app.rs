//! The application: the surfaces, the model, and the one place edits land.
//!
//! Every mutation to the patch happens here, whether it came from a pointer
//! or from a sentence. That is what keeps undo, recording and the god agent
//! working the same way — a surface that edited the model directly would be
//! a second author, and the first thing to go wrong would be a history that
//! did not match what was on screen.

use crate::spec::{edit, Edit, Element, Graph, NodeId, Price, Program, System, Target};
use crate::takes::Takes;
use crate::ui::{
    canvas::Canvas,
    chat::{Chat, Voice},
    meter::Meter,
    palette::Palette,
    theme::{self, Ink},
    Intent,
};

/// A checked Rebis system ready for Kaos's shared run modal.
///
/// The system studio never starts a second runner while it is embedded. It
/// describes the exact artifact and lets the Kaos host decide mode, model,
/// authority, access and lifecycle in its normal run flow.
#[derive(Clone, Debug)]
pub struct SystemRunRequest {
    /// Exact Rebis source compiled from the system at the instant Run was
    /// pressed. This is the only artifact the host may execute.
    pub source: String,
    /// The declared request input, retained as execution provenance and for
    /// an evaluation capture when the run settles.
    pub input: String,
    /// Language-derived lower-bound cost shown before the run was requested.
    pub price: Price,
    /// Blocks that make up this system revision. They remain local to the
    /// system canvas; the Kaos host owns its own visual-node ids.
    pub blocks: Vec<NodeId>,
}

/// A lifecycle state supplied by the Kaos run supervisor.
///
/// This deliberately has no process or UI dependency, so the framework can
/// receive the same facts from a visual tab, a terminal host, or an API host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostRunState {
    Permission,
    Queued,
    Running,
    Complete,
    Abstained,
    Cancelled,
}

impl HostRunState {
    #[must_use]
    pub const fn terminal(self) -> bool {
        matches!(self, Self::Complete | Self::Abstained | Self::Cancelled)
    }

    #[must_use]
    pub const fn label(self, paused: bool) -> &'static str {
        match (self, paused) {
            (Self::Permission, _) => "permission",
            (Self::Queued, _) => "queued",
            (Self::Running, true) => "paused",
            (Self::Running, false) => "running",
            (Self::Complete, _) => "complete",
            (Self::Abstained, _) => "abstained",
            (Self::Cancelled, _) => "cancelled",
        }
    }
}

/// The read-only facts the shared Kaos supervisor sends to the system.
#[derive(Clone, Debug)]
pub struct HostRunSnapshot {
    pub id: u64,
    pub state: HostRunState,
    pub paused: bool,
    pub model: String,
    /// The canonical retained run output, with no alternate system-side log.
    pub output: String,
    /// A compact description of the live step, when the supervisor has one.
    pub activity: Option<String>,
}

/// Messages emitted by the embedded system surface for its Kaos host.
#[derive(Clone, Debug)]
pub enum HostEvent {
    RequestRun(SystemRunRequest),
    CancelRun(u64),
    /// The studio's light/dark control was used and the choice persisted.
    /// The host owns the window's style, so it re-dresses itself.
    ThemeChanged,
}

/// A destructive operation staged by a visible System control. Models and
/// host lifecycle updates cannot manufacture one of these; the app renders it
/// as its own egui modal and only the follow-up button performs the operation.
enum Confirmation {
    Disconnect { at: NodeId, inlet: usize },
    RemoveElement(NodeId),
    StopModel,
    OpenSession(Box<crate::Session>),
    FreshSession,
    ForgetSession(std::path::PathBuf),
    ClearSessions,
    CloseWindow,
}

#[derive(Clone, Debug)]
struct AttachedRun {
    id: u64,
    source: String,
    input: String,
    price: Price,
    state: HostRunState,
    paused: bool,
    model: String,
    terminal_recorded: bool,
}

/// Make canonical run output readable before it reaches a conversation or an
/// evaluation case. The raw retained log remains intact in Kaos Runs; this is
/// only the human-facing summary in the system tab.
fn host_answer(output: &str) -> String {
    let clean = kaos_core::chat::clean_chat_reply(output);
    let answer = clean
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            ![
                "event ",
                "firing ",
                "model ",
                "step ",
                "queued ",
                "started ",
                "complete ",
                "paused ",
                "resumed ",
                "healing ",
                "cancelled ",
            ]
            .iter()
            .any(|prefix| trimmed.starts_with(prefix))
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    if answer.is_empty() {
        clean.trim().to_string()
    } else {
        answer
    }
}

pub struct App {
    ui_id: egui::Id,
    /// The system being built — the same artifact the command line loads,
    /// a file holds and the runner runs. The studio is a view of it, not a
    /// second model of it.
    system: System,
    takes: Takes,
    canvas: Canvas,
    rail: Palette,
    meter: Meter,
    chat: Chat,
    light: bool,
    /// Undo, over whole systems rather than over graphs: a builder can
    /// change the name and the contract in the same turn it rewires, and
    /// undo that only put the wires back would be a lie.
    history: Vec<System>,
    /// A turn the agent is working on, waiting to land.
    pending: Option<std::sync::mpsc::Receiver<String>>,
    pending_activity: Option<std::sync::mpsc::Receiver<String>>,
    pending_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The one destructive operation waiting for a person to choose.
    confirmation: Option<Confirmation>,
    close_confirmed: bool,
    /// A run in flight. Off the UI thread, because a patch can be minutes
    /// of model calls and a frozen window is a window people force-quit.
    running: Option<std::sync::mpsc::Receiver<crate::run::Outcome>>,
    /// What the run was asked, kept so the take records the right input.
    running_input: String,
    /// A normal Kaos run attached to this embedded system tab. The tab never
    /// owns its child process; it only receives its canonical lifecycle.
    attached_run: Option<AttachedRun>,
    /// The unit whose editor is open.
    editing: Option<crate::spec::NodeId>,
    /// The host's settings, repaired on load.
    settings: crate::settings::Settings,
    /// Whether the settings screen is showing instead of the chat.
    showing_settings: bool,
    /// Whether the exact generated Rebis artifact is open for inspection.
    showing_rebis: bool,
    /// A `/run` the builder asked for, waiting for the host to decide how.
    ///
    /// Not run where it is noticed: standalone, this crate starts the child;
    /// embedded in Kaos Visual, the host owns the run desk and this must
    /// become a request rather than a second process. Recording the wish and
    /// letting each host answer it is what keeps those two the same run.
    wants_run: bool,
    /// The session this system belongs to. Saved as you work rather than
    /// on a button, because a studio you have to remember to save is a
    /// studio that loses work.
    session: crate::Session,
    picker: crate::ui::sessions::Picker,
    /// Whether this studio owns its window's style. Embedded, the host does,
    /// and installing the studio's style would undress the host around it.
    owns_theme: bool,
    /// A theme change the embedded host has not been told about yet.
    theme_changed: bool,
}

/// An empty graph to read from if a system somehow has none.
///
/// The studio only ever opens graph-backed systems — authored Rebis is
/// preserved rather than drawn — so this is never reached in practice. It
/// exists because a studio that panics on an imported system is worse than
/// one that shows it as empty.
fn no_graph() -> &'static Graph {
    static EMPTY: std::sync::OnceLock<Graph> = std::sync::OnceLock::new();
    EMPTY.get_or_init(Graph::new)
}

impl App {
    /// The graph this studio draws.
    fn graph(&self) -> &Graph {
        self.system.graph().unwrap_or_else(|| no_graph())
    }

    /// The graph this studio edits.
    fn graph_mut(&mut self) -> &mut Graph {
        if self.system.graph().is_none() {
            self.system.program = Program::Graph(Graph::new());
        }
        self.system
            .graph_mut()
            .expect("a graph was just put in place")
    }

    /// Whether this embedded studio is waiting on the same visible,
    /// destructive confirmation its buttons use. Hosts include this in their
    /// global modal gate so an API caller cannot act behind the scrim.
    #[must_use]
    pub fn api_confirmation_pending(&self) -> bool {
        self.confirmation.is_some()
    }

    /// The complete semantic state of the embedded System studio.
    ///
    /// Pointer geometry is represented by the graph's persisted node
    /// positions and edits, not by synthesising mouse events. This keeps an
    /// API-authored system identical to one authored on the canvas.
    #[must_use]
    pub fn api_state(&self) -> serde_json::Value {
        use serde_json::json;
        let built = self.system.build();
        let transcript = self
            .chat
            .lines
            .iter()
            .map(|line| {
                let voice = match line.voice {
                    Voice::Person => "person",
                    Voice::Agent => "agent",
                    Voice::Edit => "edit",
                    Voice::Host => "host",
                };
                json!({"voice":voice,"text":line.text})
            })
            .collect::<Vec<_>>();
        let attached = self.attached_run.as_ref().map(|run| {
            json!({
                "id":run.id,"state":run.state.label(run.paused),"paused":run.paused,
                "model":run.model,"terminal":run.state.terminal()
            })
        });
        json!({
            "system":serde_json::to_value(&self.system).unwrap_or(serde_json::Value::Null),
            "source":built.source,"source_hash":built.source_hash,
            "price":{"calls":built.price.fires,"weight":built.price.weight,"unbounded":built.price.unbounded},
            "diagnostics":built.diagnostics,"clean":built.is_clean(),
            "takes":serde_json::to_value(&self.takes).unwrap_or(serde_json::Value::Null),
            "transcript":transcript,"model_active":self.pending.is_some(),
            "activity":self.chat.activity,"running":self.running.is_some(),
            "attached_run":attached,"selected":self.canvas.selected,
            "undo":self.history.len(),"confirmation_pending":self.confirmation.is_some(),
            "session":{"id":self.session.id,"title":self.session.title,"folder":self.session.folder,"touched":self.session.touched},
            "view":{"settings":self.showing_settings,"rebis":self.showing_rebis,"light":self.light}
        })
    }

    /// Execute one System-studio action and return host work separately.
    /// Destructive controls stage this studio's own visible confirmation;
    /// running goes through the host's ordinary launch-review dialog.
    pub fn api_control(
        &mut self,
        value: &serde_json::Value,
    ) -> Result<(serde_json::Value, Vec<HostEvent>), String> {
        use serde_json::json;
        if self.confirmation.is_some() {
            return Err("the System studio is waiting for the user's confirmation".into());
        }
        let action = value["action"]
            .as_str()
            .map(str::trim)
            .filter(|action| !action.is_empty())
            .ok_or("system.control needs an action")?;
        let mut events = Vec::new();
        let result = match action {
            "ask" => {
                let message = value["message"]
                    .as_str()
                    .map(str::trim)
                    .filter(|message| !message.is_empty())
                    .ok_or("ask needs a message")?;
                self.ask(message.to_string());
                json!({"status":if self.pending.is_some() { "started" } else { "not_started" }})
            }
            "interrupt" => {
                if self.pending.is_some() {
                    self.request_confirmation(Confirmation::StopModel);
                    json!({"status":"awaiting_confirmation","target":"model"})
                } else if let Some(id) = self
                    .attached_run
                    .as_ref()
                    .filter(|run| !run.state.terminal())
                    .map(|run| run.id)
                {
                    events.push(HostEvent::CancelRun(id));
                    json!({"status":"awaiting_confirmation","target":"run","run":id})
                } else {
                    return Err("the System studio has no active work to interrupt".into());
                }
            }
            "edit" => {
                let edits: Vec<Edit> = serde_json::from_value(value["edits"].clone())
                    .map_err(|error| format!("invalid system edits: {error}"))?;
                if edits.is_empty() {
                    return Err("edit needs at least one edit".into());
                }
                let destructive = edits
                    .iter()
                    .filter(|edit| matches!(edit, Edit::Remove { .. } | Edit::Disconnect { .. }))
                    .count();
                if destructive > 0 {
                    if edits.len() != 1 {
                        return Err("a destructive system edit must be proposed alone so its confirmation names exactly what will change".into());
                    }
                    match &edits[0] {
                        Edit::Remove { at } => {
                            let id = self.api_target(at)?;
                            self.request_confirmation(Confirmation::RemoveElement(id));
                        }
                        Edit::Disconnect { at } => {
                            let id = self.api_target(at)?;
                            self.request_confirmation(Confirmation::Disconnect {
                                at: id,
                                inlet: 0,
                            });
                        }
                        _ => unreachable!(),
                    }
                    json!({"status":"awaiting_confirmation"})
                } else {
                    let before = self.system.clone();
                    let done = self
                        .system
                        .apply_all(edits)
                        .map_err(|error| error.to_string())?;
                    self.history.push(before);
                    if self.history.len() > 64 {
                        self.history.remove(0);
                    }
                    let said = done
                        .iter()
                        .map(|done| done.said.clone())
                        .collect::<Vec<_>>();
                    for line in &said {
                        self.chat.say(Voice::Edit, format!("· {line}"));
                    }
                    self.remember();
                    json!({"applied":said})
                }
            }
            "select" => {
                self.canvas.selected = match value.get("node") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(node) => {
                        let id = node
                            .as_u64()
                            .and_then(|id| u32::try_from(id).ok())
                            .ok_or("node must be a u32 or null")?;
                        if self.graph().node(id).is_none() {
                            return Err("unknown system node".into());
                        }
                        Some(id)
                    }
                };
                self.editing = self.canvas.selected;
                json!({"selected":self.canvas.selected})
            }
            "undo" => {
                let changed = if let Some(previous) = self.history.pop() {
                    self.system = previous;
                    self.remember();
                    true
                } else {
                    false
                };
                json!({"changed":changed,"undo":self.history.len()})
            }
            "validate" => json!({
                "clean":self.system.build().is_clean(),
                "diagnostics":self.system.build().diagnostics
            }),
            "run" => {
                let request = self.api_run_request()?;
                let calls = request.price.fires;
                events.push(HostEvent::RequestRun(request));
                json!({"status":"awaiting_launch_settings","calls":calls})
            }
            "publish" => {
                let before = self.graph().nodes.len();
                self.publish();
                let published = self.graph().nodes.len() > before;
                json!({"published":published})
            }
            "view" => {
                let section = value["section"].as_str().ok_or("view needs a section")?;
                match section {
                    "workspace" => {
                        self.showing_settings = false;
                        self.showing_rebis = false;
                    }
                    "settings" => self.showing_settings = true,
                    "rebis" | "system" => self.showing_rebis = true,
                    other => return Err(format!("unknown System view {other:?}")),
                }
                json!({"section":section})
            }
            "session-list" => {
                let sessions = crate::Session::all()
                    .into_iter()
                    .map(|(path, session)| {
                        json!({
                            "path":path,"id":session.id,"title":session.title,
                            "folder":session.folder,"touched":session.touched,
                            "summary":session.summary()
                        })
                    })
                    .collect::<Vec<_>>();
                json!({"sessions":sessions})
            }
            "session-open" | "session-forget" => {
                let selector = value["session"]
                    .as_str()
                    .map(str::trim)
                    .filter(|selector| !selector.is_empty())
                    .ok_or("session action needs a session selector")?;
                let (path, session) = crate::Session::all()
                    .into_iter()
                    .find(|(path, session)| {
                        path == std::path::Path::new(selector)
                            || session.id == selector
                            || session.title.eq_ignore_ascii_case(selector)
                    })
                    .ok_or("unknown System session")?;
                if action == "session-open" {
                    self.request_confirmation(Confirmation::OpenSession(Box::new(session)));
                } else {
                    self.request_confirmation(Confirmation::ForgetSession(path));
                }
                json!({"status":"awaiting_confirmation","action":action})
            }
            "session-new" => {
                self.request_confirmation(Confirmation::FreshSession);
                json!({"status":"awaiting_confirmation"})
            }
            "session-clear" => {
                self.request_confirmation(Confirmation::ClearSessions);
                json!({"status":"awaiting_confirmation"})
            }
            other => return Err(format!("unknown System control {other:?}")),
        };
        Ok((result, events))
    }

    fn api_target(&self, target: &Target) -> Result<NodeId, String> {
        match target {
            Target::Id(id) if self.graph().node(*id).is_some() => Ok(*id),
            Target::Named(name) => self.graph().find(name).ok_or("unknown system node".into()),
            Target::Id(_) => Err("unknown system node".into()),
        }
    }

    fn api_run_request(&self) -> Result<SystemRunRequest, String> {
        let input = self
            .graph()
            .nodes
            .iter()
            .find_map(|node| match &node.element {
                Element::Source { text } => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let mut checked = self.system.clone();
        if self.meter.ceiling > 0 {
            checked.profile.call_ceiling = Some(self.meter.ceiling);
        }
        let built = checked.ready().map_err(|why| why.to_string())?;
        Ok(SystemRunRequest {
            source: built.source,
            input,
            price: built.price,
            blocks: self.graph().nodes.iter().map(|node| node.id).collect(),
        })
    }

    #[must_use]
    pub fn new(cc: &eframe::CreationContext<'_>, resuming: Option<crate::Session>) -> App {
        theme::install_fonts(&cc.egui_ctx);
        Self::build(&cc.egui_ctx, resuming, true)
    }

    /// Construct the system studio for a pane owned by another egui application.
    /// The host supplies its context so it can install the shared Kaos palette without
    /// opening a second native window.
    #[must_use]
    pub fn embedded(ctx: &egui::Context, resuming: Option<crate::Session>) -> App {
        Self::build(ctx, resuming, false)
    }

    /// Attach the run the normal Kaos modal just submitted for this system.
    ///
    /// The source and price come from the request, not from the current
    /// canvas: a person may continue editing while a run is in flight, and
    /// execution provenance must describe what actually ran.
    pub fn attach_host_run(&mut self, id: u64, request: SystemRunRequest) {
        self.attached_run = Some(AttachedRun {
            id,
            source: request.source,
            input: request.input,
            price: request.price,
            state: HostRunState::Queued,
            paused: false,
            model: String::new(),
            terminal_recorded: false,
        });
        self.chat.thinking = true;
        self.chat.activity(format!(
            "Kaos run #{id} queued · waiting for the shared harness"
        ));
        self.chat.say(
            Voice::Host,
            format!(
                "Kaos run #{id} accepted · this system is now supervised by the normal run desk"
            ),
        );
        self.remember();
    }

    /// The host run this system follows, and whether its settled output is
    /// still wanted. Lets the host build only the snapshot that will be read.
    pub fn observed_host_run(&self) -> Option<(u64, bool)> {
        self.attached_run
            .as_ref()
            .map(|run| (run.id, !run.terminal_recorded))
    }

    /// Apply one read-only lifecycle snapshot from Kaos's shared run desk.
    ///
    /// This is intentionally a host boundary rather than a process API. The
    /// system gets real streaming status and canonical output without starting
    /// a second child or maintaining a parallel log.
    pub fn observe_host_run(&mut self, snapshot: HostRunSnapshot) {
        let Some(attached) = self.attached_run.as_mut() else {
            return;
        };
        if attached.id != snapshot.id {
            return;
        }
        attached.state = snapshot.state;
        attached.paused = snapshot.paused;
        attached.model = snapshot.model.clone();
        let terminal = snapshot.state.terminal();
        let newly_terminal = terminal && !attached.terminal_recorded;
        if newly_terminal {
            attached.terminal_recorded = true;
        }
        let provenance = newly_terminal.then(|| {
            (
                attached.input.clone(),
                attached.source.clone(),
                attached.price,
                attached.id,
            )
        });

        if !terminal {
            self.chat.thinking = true;
            let activity = snapshot.activity.unwrap_or_else(|| {
                format!(
                    "Kaos run #{} · {}{}",
                    snapshot.id,
                    snapshot.state.label(snapshot.paused),
                    if snapshot.model.trim().is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", snapshot.model)
                    }
                )
            });
            self.chat.activity(activity);
            return;
        }

        self.chat.thinking = false;
        self.chat.activity = None;
        let Some((input, source, price, id)) = provenance else {
            return;
        };
        match snapshot.state {
            HostRunState::Complete => {
                let answer = host_answer(&snapshot.output);
                if answer.trim().is_empty() {
                    self.chat.say(
                        Voice::Host,
                        format!("Kaos run #{id} completed without visible output"),
                    );
                } else {
                    self.chat.say(Voice::Agent, answer.clone());
                }
                if self.graph().has_armed_recorder() {
                    self.takes.record_source(&input, &answer, &source, price);
                    self.chat.say(
                        Voice::Host,
                        format!("captured Kaos run #{id} as an evaluation case"),
                    );
                } else {
                    self.chat.say(
                        Voice::Host,
                        "run completed · enable Evaluation capture to retain this canonical result",
                    );
                }
            }
            HostRunState::Abstained => self.chat.say(
                Voice::Host,
                format!("Kaos run #{id} abstained · inspect its run record for the gate result"),
            ),
            HostRunState::Cancelled => self
                .chat
                .say(Voice::Host, format!("Kaos run #{id} cancelled")),
            HostRunState::Permission | HostRunState::Queued | HostRunState::Running => {}
        }
        self.remember();
    }

    fn build(ctx: &egui::Context, resuming: Option<crate::Session>, install_theme: bool) -> App {
        // The theme is the host's, so the studio matches the terminal.
        let settings = crate::settings::Settings::load();
        let light = settings.get("theme") != "dark";
        let ink = if light { Ink::light() } else { Ink::dark() };
        if install_theme {
            theme::install(ctx, ink, light);
        }
        static NEXT_UI: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut app = App {
            ui_id: egui::Id::new((
                "system-instance",
                NEXT_UI.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            )),
            system: System::default(),
            takes: Takes::default(),
            canvas: Canvas::default(),
            rail: Palette::default(),
            meter: Meter::default(),
            chat: Chat::default(),
            light,
            history: Vec::new(),
            pending: None,
            pending_activity: None,
            pending_cancel: None,
            confirmation: None,
            close_confirmed: false,
            running: None,
            running_input: String::new(),
            attached_run: None,
            editing: None,
            settings,
            showing_settings: false,
            showing_rebis: false,
            wants_run: false,
            session: crate::Session::default(),
            picker: crate::ui::sessions::Picker::default(),
            owns_theme: install_theme,
            theme_changed: false,
        };
        match resuming {
            Some(session) => app.resume(session),
            None => app.opening_patch(),
        }
        // Anything decided for the person is said once, plainly, where they
        // are already looking — a repaired default nobody is told about is
        // a default nobody can correct.
        let complaints: Vec<String> = app.settings.complaints().to_vec();
        for note in complaints {
            app.chat.say(Voice::Host, note);
        }
        app
    }

    /// A new system is never a blank page: it opens on the shape a chat turn
    /// actually runs, so the first thing you see is something that works
    /// and can be taken apart.
    fn opening_patch(&mut self) {
        self.system.manifest.name = "Untitled system".into();
        let source = self.graph_mut().place(
            Element::Source {
                text: "the request".into(),
            },
            48.0,
            120.0,
        );
        let work = self.graph_mut().place(
            Element::Escalate {
                brief: "Do the work and give the result.".into(),
                effort: crate::spec::Effort::Low,
            },
            240.0,
            108.0,
        );
        let keep = self
            .graph_mut()
            .place(Element::Recorder { armed: true }, 456.0, 120.0);
        let out = self.graph_mut().place(Element::Out, 624.0, 126.0);
        let graph = self.graph_mut();
        graph.connect(source, 0, work, 0);
        graph.connect(work, 0, keep, 0);
        graph.connect(keep, 0, out, 0);
        if let Some(n) = graph.node_mut(work) {
            n.label = "the work".into();
        }
        self.chat.say(
            Voice::Host,
            "This system opens on the shape a chat turn runs: one take, a cheap check of it, and \
             a second look only where the check doubts. Ask for changes and they are made here.",
        );
    }

    /// Pick a session back up: the system, the takes, and what was said.
    fn resume(&mut self, session: crate::Session) {
        self.system = session.system.clone();
        self.takes = session.takes.clone();
        for (voice, text) in &session.said {
            let voice = match voice.as_str() {
                "person" => Voice::Person,
                "agent" => Voice::Agent,
                "edit" => Voice::Edit,
                _ => Voice::Host,
            };
            self.chat.say(voice, text.clone());
        }
        self.session = session;
        let price = self.system.build().price;
        let elements = self.graph().nodes.len();
        self.chat.say(
            Voice::Host,
            format!(
                "resumed · {elements} element{}, {} take{}, {} calls at the floor",
                if elements == 1 { "" } else { "s" },
                self.takes.kept.len(),
                if self.takes.kept.len() == 1 { "" } else { "s" },
                price.fires
            ),
        );
    }

    /// Write the session down.
    ///
    /// Called after anything worth keeping rather than from a button: a
    /// studio you have to remember to save is a studio that loses work,
    /// and the failure only shows up when it is too late to fix.
    fn remember(&mut self) {
        self.session.system = self.system.clone();
        self.session.takes = self.takes.clone();
        self.session.said = self
            .chat
            .lines
            .iter()
            .map(|l| {
                (
                    match l.voice {
                        Voice::Person => "person",
                        Voice::Agent => "agent",
                        Voice::Edit => "edit",
                        Voice::Host => "host",
                    }
                    .to_string(),
                    l.text.clone(),
                )
            })
            .collect();
        if let Err(why) = self.session.save() {
            self.chat.say(Voice::Host, format!("could not save: {why}"));
        }
    }

    fn snapshot(&mut self) {
        self.history.push(self.system.clone());
        if self.history.len() > 64 {
            self.history.remove(0);
        }
    }

    fn stop_pending(&mut self) {
        if let Some(cancel) = &self.pending_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.pending = None;
        self.pending_activity = None;
        self.pending_cancel = None;
        self.chat.thinking = false;
        self.chat.activity = None;
    }

    fn apply(&mut self, intents: Vec<Intent>) {
        for intent in intents {
            match intent {
                Intent::Select(id) => {
                    self.canvas.selected = id;
                    // The editor belongs to the unit, so selecting one IS
                    // opening it — there is no second gesture to learn.
                    self.editing = id;
                }
                Intent::Move { id, x, y } => {
                    if let Some(n) = self.graph_mut().node_mut(id) {
                        n.x = x.max(0.0);
                        n.y = y.max(0.0);
                    }
                }
                Intent::Place { element, x, y } => {
                    self.snapshot();
                    let id = self.graph_mut().place(element, x, y);
                    self.canvas.selected = Some(id);
                }
                Intent::Connect {
                    from,
                    out,
                    to,
                    inlet,
                } => {
                    self.snapshot();
                    self.graph_mut().connect(from, out, to, inlet);
                }
                Intent::Disconnect { at, inlet } => {
                    self.request_confirmation(Confirmation::Disconnect { at, inlet });
                }
                Intent::Turn { id, knob, notch } => {
                    let before = self.system.clone();
                    if let Some(node) = self.graph_mut().node_mut(id) {
                        // Only snapshot when something really moved, so a
                        // drag across one knob is one undo and not thirty.
                        if crate::ui::controls::set(&mut node.element, knob, notch) {
                            self.history.push(before);
                            if self.history.len() > 64 {
                                self.history.remove(0);
                            }
                        }
                    }
                }
                Intent::Remove(id) => {
                    self.request_confirmation(Confirmation::RemoveElement(id));
                }
                Intent::Ask(said) => self.ask(said),
                Intent::Interrupt => {
                    if self.pending.is_some() {
                        self.request_confirmation(Confirmation::StopModel);
                    }
                }
                Intent::Run => self.run(),
                Intent::Publish => self.publish(),
            }
        }
    }

    /// Hand the turn to the builder that edits the system.
    ///
    /// The agent is given the vocabulary, the patch as it stands, and what
    /// the patch currently costs — the last of those matters, because an
    /// agent asked to make something cheaper needs to know what it is
    /// spending, and asking it to guess would put a made-up number in front
    /// of a person who has every reason to believe it.
    fn ask(&mut self, said: String) {
        if self.pending.is_some() {
            self.chat.say(
                Voice::Host,
                "already working · interrupt the current turn first",
            );
            return;
        }
        self.session.title_from(&said);
        let mut memory = kaos_core::sessions::Session::new(
            kaos_core::config::setting("KAOS_MODEL").unwrap_or_default(),
            self.session.folder.clone(),
        );
        for line in &self.chat.lines {
            let role = match line.voice {
                Voice::Person => kaos_core::sessions::Role::User,
                Voice::Agent | Voice::Edit => kaos_core::sessions::Role::Model,
                Voice::Host => continue,
            };
            memory.push(role, line.text.clone());
        }
        self.chat.say(Voice::Person, said.clone());
        // Persist the turn before handing it to a model. If the process is
        // interrupted while a response is in flight, the conversation is
        // still available from the sessions picker.
        self.remember();
        memory.id = format!("system-{}", self.session.id);
        self.chat.thinking = true;
        // The builder is given the vocabulary, the system as it stands, and
        // what it costs. The last of those matters: an agent asked to make
        // something cheaper needs to know what it is spending, and asking it
        // to guess would put a made-up number in front of a person who has
        // every reason to believe it.
        let brief = format!(
            "{}\n\n{}\n\nTHE PERSON SAYS:\n{said}",
            edit::vocabulary(),
            self.state_of_play()
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let (activity_tx, activity_rx) = std::sync::mpsc::channel();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
        std::thread::spawn(move || {
            let reply = match (crate::mind::Host { cwd }).ask_session_cancellable(
                &memory,
                &brief,
                worker_cancel,
                |status| {
                    let _ = activity_tx.send(status);
                },
            ) {
                Ok(reply) => reply,
                Err(error) => format!("the host did not answer: {error}"),
            };
            let _ = tx.send(reply);
        });
        self.pending = Some(rx);
        self.pending_activity = Some(activity_rx);
        self.pending_cancel = Some(cancel);
    }

    /// What the builder is told about the system it is editing.
    ///
    /// The whole envelope, not just the drawing — a builder that cannot see
    /// the contract will keep proposing one, and a builder that cannot see
    /// the ceiling will keep proposing systems that will not run.
    fn state_of_play(&self) -> String {
        let built = self.system.build();
        let mut out = String::from("THE SYSTEM AS IT STANDS:\n");
        out.push_str(&format!("  name: {}\n", self.system.manifest.name));
        if !self.system.manifest.description.is_empty() {
            out.push_str(&format!("  about: {}\n", self.system.manifest.description));
        }
        for field in &self.system.contract.inputs {
            out.push_str(&format!(
                "  takes: {} — {}\n",
                field.name, field.description
            ));
        }
        for field in &self.system.contract.outputs {
            out.push_str(&format!(
                "  gives: {} — {}\n",
                field.name, field.description
            ));
        }
        for expectation in &self.system.contract.expectations {
            out.push_str(&format!(
                "  expects: {} — {}\n",
                expectation.name, expectation.description
            ));
        }
        if let Some(ceiling) = self.system.profile.call_ceiling {
            out.push_str(&format!("  ceiling: {ceiling} calls\n"));
        }
        out.push_str("\nIN IT NOW:\n");
        if self.graph().nodes.is_empty() {
            out.push_str("  (nothing yet)\n");
        }
        for node in &self.graph().nodes {
            out.push_str(&format!("  {} ({})\n", node.name(), node.element.kind()));
        }
        out.push_str(&format!(
            "\nIT COSTS: {} calls ({} weighted).",
            built.price.fires, built.price.weight
        ));
        if !built.is_clean() {
            out.push_str(&format!(
                "\n\nIT DOES NOT CHECK OUT YET:\n  {}",
                built.diagnostics.join("\n  ")
            ));
        }
        out
    }

    /// Land a turn the builder finished.
    fn land(&mut self, reply: String) {
        self.chat.thinking = false;
        self.chat.activity = None;
        // The answer is here. Whether anybody has read it depends on where
        // they were looking, which only the frame can know — so the flag is
        // raised here and the pane itself clears it the moment it is drawn.
        self.chat.wants_attention = true;
        let reply = edit::parse(&reply);
        if !reply.prose.trim().is_empty() {
            self.chat.say(Voice::Agent, reply.prose.clone());
        }
        if reply.edits.is_empty() {
            self.wants_run |= reply.run;
            self.remember();
            return;
        }
        self.snapshot();
        let applied = self.system.apply_each(reply.edits);
        for done in &applied.done {
            self.chat.say(Voice::Edit, format!("· {done}"));
        }
        for refused in &applied.refused {
            self.chat.say(Voice::Host, format!("could not: {refused}"));
        }
        // What the builder made is checked exactly as something drawn by
        // hand is — it gets no benefit of the doubt for having been
        // generated.
        let built = self.system.build();
        if !built.is_clean() {
            self.chat.say(
                Voice::Host,
                format!(
                    "it does not check out yet: {}",
                    built.diagnostics[0]
                        .split(" — hint:")
                        .next()
                        .unwrap_or(&built.diagnostics[0])
                ),
            );
        }
        self.chat.say(
            Voice::Host,
            format!("it now costs {} calls", built.price.fires),
        );
        self.remember();
        self.wants_run |= reply.run;
    }

    /// Spend.
    ///
    /// The gates live in [`crate::run`] rather than here, so a run started
    /// from a button and one the agent asks for pass through exactly the
    /// same refusals.
    fn run(&mut self) {
        if self.running.is_some() {
            self.chat.say(Voice::Host, "already running");
            return;
        }
        if !self.settings.can_run() {
            self.chat.say(
                Voice::Host,
                "No model is set, so nothing can run. Building, pricing and typechecking all \
                 work without one — set a model in settings when you want to spend.",
            );
            return;
        }
        let price = self.system.build().price;
        self.running_input = self
            .graph()
            .nodes
            .iter()
            .find_map(|n| match &n.element {
                Element::Source { text } => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_default();
        self.chat.say(
            Voice::Host,
            format!(
                "running · {} calls at the floor{}",
                price.fires,
                if price.unbounded {
                    ", and a loop means it may be more"
                } else {
                    ""
                }
            ),
        );
        // The meter's ceiling is the system's ceiling: the number a person
        // sets on screen is the same guard the command line and a build
        // script enforce, and there is nowhere else for it to live.
        let mut running = self.system.clone();
        if self.meter.ceiling > 0 {
            running.profile.call_ceiling = Some(self.meter.ceiling);
        }
        let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::run::system(&running, &cwd));
        });
        self.running = Some(rx);
    }

    /// A run came back.
    fn landed(&mut self, outcome: crate::run::Outcome) {
        match outcome {
            crate::run::Outcome::Answered { answer, .. } => {
                self.chat.say(Voice::Agent, answer.clone());
                let input = self.running_input.clone();
                if self.graph().has_armed_recorder() {
                    let system = self.system.clone();
                    self.takes.record(&input, &answer, &system);
                    let history: Vec<_> =
                        self.takes.history_of(&input).into_iter().cloned().collect();
                    if history.len() >= 2 {
                        let a = &history[history.len() - 2];
                        let b = &history[history.len() - 1];
                        for note in self.takes.drift(a, b) {
                            self.chat.say(Voice::Host, note);
                        }
                    }
                } else {
                    self.chat.say(
                        Voice::Host,
                        "not recorded · arm a recorder to keep this take",
                    );
                }
            }
            crate::run::Outcome::Refused { why } => self.chat.say(Voice::Host, why),
        }
        self.remember();
    }

    /// Publish what is here as a reusable component.
    ///
    /// Published to the shared library on disk rather than only folded into
    /// this canvas, because a component nobody else can place is not a
    /// component. The placement made here is a *release*: it carries the
    /// source it was published with, so a later republish cannot change a
    /// system that already depends on it.
    fn publish(&mut self) {
        if self.graph().nodes.len() < 2 {
            return;
        }
        let component = match crate::spec::Component::publish(&self.system) {
            Ok(component) => component,
            Err(why) => {
                self.chat.say(
                    Voice::Host,
                    format!(
                        "nothing was published: {why}. A component has to be a system that runs."
                    ),
                );
                return;
            }
        };
        let library = crate::spec::Components::shared();
        if let Err(why) = library.put(&component) {
            self.chat
                .say(Voice::Host, format!("could not publish: {why}"));
            return;
        }
        let (name, fires) = (component.name.clone(), component.price().fires);
        self.snapshot();
        let id = self.graph_mut().place(component.element(), 48.0, 360.0);
        self.canvas.selected = Some(id);
        self.chat.say(
            Voice::Host,
            format!("`{name}` published — {fires} calls, placeable in any system"),
        );
        self.remember();
    }

    fn workspace_panels(&mut self, ui: &mut egui::Ui, ink: Ink, intents: &mut Vec<Intent>) {
        use crate::ui::docking::{DockLayout, Panel};
        if self.confirmation.is_some() {
            ui.disable();
        }
        let ctx = ui.ctx().clone();
        let panels = [
            Panel::new(0, "Elements", [130.0, 140.0]),
            Panel::new(1, "System canvas", [220.0, 200.0]),
            Panel::new(
                2,
                "Builder",
                [if self.chat.expanded { 390.0 } else { 240.0 }, 180.0],
            ),
        ];
        DockLayout::stored(
            ui,
            "system-workspace",
            || DockLayout::columns(&[(0, 174.0), (1, 650.0), (2, 310.0)]),
            &panels,
            None,
            |ui, id| match id {
                0 => {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            intents.extend(self.rail.show(ui, ink));
                        });
                }
                1 => {
                    self.canvas.live = self.running.is_some()
                        || self
                            .attached_run
                            .as_ref()
                            .is_some_and(|run| !run.state.terminal());
                    let App { canvas, system, .. } = self;
                    intents.extend(canvas.show(
                        ui,
                        system.graph().unwrap_or_else(|| no_graph()),
                        ink,
                    ));
                }
                _ => {
                    let panels = [
                        Panel::new(0, "Chat · settings", [230.0, 160.0])
                            .attention(self.chat.wants_attention),
                        Panel::new(1, "Cost", [160.0, 75.0]),
                    ];
                    DockLayout::stored(
                        ui,
                        "system-builder",
                        || DockLayout::rows(&[(0, 5.0), (1, 1.0)]),
                        &panels,
                        None,
                        |ui, id| {
                            if id == 1 {
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    let App { meter, system, .. } = self;
                                    meter.show(
                                        ui,
                                        system.graph().unwrap_or_else(|| no_graph()),
                                        ink,
                                    );
                                });
                            } else if self.showing_settings {
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    if crate::ui::settings::show(ui, &mut self.settings, ink) {
                                        self.light = self.settings.get("theme") != "dark";
                                        self.restyle(&ctx);
                                    }
                                });
                            } else {
                                intents.extend(self.chat.show(ui, ink));
                                // The conversation is on screen, so whatever
                                // answer it was holding has been read.
                                self.chat.wants_attention = false;
                            }
                        },
                    );
                }
            },
        );
    }

    /// Draw the system studio inside a host application's tab. Kaos Visual owns
    /// the window chrome and tab strip; this method owns the complete system work
    /// surface (toolbar, element palette, infinite canvas, meter, chat/settings,
    /// editor popover and global session picker) without creating nested
    /// native panels or another eframe window.
    pub fn show_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> Vec<HostEvent> {
        let background_input =
            crate::ui::confirmation::BackgroundInput::new(ctx, self.confirmation.is_some());
        self.poll_workers(ctx);
        let ink = if self.light {
            Ink::light()
        } else {
            Ink::dark()
        };
        let mut intents = Vec::new();

        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("System")
                    .font(theme::weighted(ui.ctx(), theme::semibold(15.0)))
                    .color(ink.ink),
            );
            ui.separator();
            let price = self.system.build().price;
            let attached = self.attached_run.as_ref();
            let busy = self.running.is_some() || attached.is_some_and(|run| !run.state.terminal());
            let label = if let Some(run) = attached.filter(|run| !run.state.terminal()) {
                format!("{} · #{}", run.state.label(run.paused), run.id)
            } else if busy {
                "running…".to_string()
            } else if price.fires == 0 {
                "run".to_string()
            } else {
                format!("run · {} calls", price.fires)
            };
            if ui
                .add_enabled(!busy, egui::Button::new(label))
                .on_hover_text("run this checked system through the normal Kaos harness")
                .clicked()
            {
                intents.push(Intent::Run);
            }
            if ui.button("sessions").clicked() {
                self.picker.reopen();
            }
            if ui.button("publish component").clicked() {
                intents.push(Intent::Publish);
            }
            if ui.button("undo").clicked() {
                if let Some(previous) = self.history.pop() {
                    self.system = previous;
                }
            }
            ui.separator();
            if ui
                .selectable_label(self.showing_rebis, "system")
                .on_hover_text(
                    "what this system is, what it promises, and the exact Rebis it will run",
                )
                .clicked()
            {
                self.showing_rebis = !self.showing_rebis;
            }
            if ui
                .button("validate")
                .on_hover_text("check the generated Rebis with the language before running")
                .clicked()
            {
                let diagnostics = self.system.build().diagnostics;
                self.chat.say(
                    Voice::Host,
                    if diagnostics.is_empty() {
                        "Rebis validation passed · the system is ready for the Kaos run modal"
                            .into()
                    } else {
                        format!("Rebis validation: {}", diagnostics.join(" · "))
                    },
                );
            }
            if ui
                .selectable_label(self.showing_settings, "config")
                .on_hover_text("edit the same Kaos configuration used by every tab")
                .clicked()
            {
                self.showing_settings = !self.showing_settings;
            }
            if ui
                .button(if self.light { "dark" } else { "light" })
                .clicked()
            {
                self.light = !self.light;
                self.restyle(ctx);
                let _ = self
                    .settings
                    .set("theme", if self.light { "light" } else { "dark" });
            }
            ui.label(
                egui::RichText::new({
                    let model = self.settings.effective("KAOS_MODEL");
                    if model.is_empty() {
                        "no model set".to_string()
                    } else {
                        model
                    }
                })
                .size(12.0)
                .color(ink.faint),
            );
        });
        ui.separator();

        self.workspace_panels(ui, ink, &mut intents);

        self.edit_overlay(ctx, ink);
        self.rebis_overlay(ctx, ink);
        self.handle_picker(ctx, ink);
        if !ctx.wants_keyboard_input()
            && ctx
                .input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
        {
            if let Some(id) = self.canvas.selected {
                intents.push(Intent::Remove(id));
            }
        }
        // The host owns the canonical run modal and run desk. Keep the run
        // request, but do not start this crate's own child run while
        // embedded in Kaos Visual — one run, one supervisor, one log.
        let run_requested = intents.iter().any(|intent| matches!(intent, Intent::Run))
            || std::mem::take(&mut self.wants_run);
        intents.retain(|intent| !matches!(intent, Intent::Run));
        let mut host_events = Vec::new();
        let attached = self
            .attached_run
            .as_ref()
            .filter(|run| !run.state.terminal())
            .map(|run| run.id);
        intents.retain(|intent| {
            if matches!(intent, Intent::Interrupt) && self.pending.is_none() {
                if let Some(id) = attached {
                    host_events.push(HostEvent::CancelRun(id));
                    return false;
                }
            }
            true
        });
        self.apply(intents);
        drop(background_input);
        self.confirmation_modal(ctx, ink);
        if run_requested {
            let input = self
                .graph()
                .nodes
                .iter()
                .find_map(|node| match &node.element {
                    Element::Source { text } => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            // The embedded path goes through the same door as every other:
            // `ready` validates the envelope, compiles, typechecks and
            // enforces the ceiling. Handing the host an artifact that had
            // skipped those would mean the studio's run and `kaos system
            // run` could disagree about whether a system is sound, and the
            // one that disagreed would be the one that spends money.
            let mut checked = self.system.clone();
            if self.meter.ceiling > 0 {
                checked.profile.call_ceiling = Some(self.meter.ceiling);
            }
            match checked.ready() {
                Ok(built) => host_events.push(HostEvent::RequestRun(SystemRunRequest {
                    source: built.source,
                    input,
                    price: built.price,
                    blocks: self.graph().nodes.iter().map(|node| node.id).collect(),
                })),
                Err(why) => self.chat.say(Voice::Host, format!("nothing ran · {why}")),
            }
        }
        if std::mem::take(&mut self.theme_changed) {
            host_events.push(HostEvent::ThemeChanged);
        }
        host_events
    }

    /// Put the current mode on screen: directly when this studio owns the
    /// window, through the host when it does not.
    fn restyle(&mut self, ctx: &egui::Context) {
        if self.owns_theme {
            let ink = if self.light {
                Ink::light()
            } else {
                Ink::dark()
            };
            theme::install(ctx, ink, self.light);
        } else {
            self.theme_changed = true;
        }
    }

    fn request_confirmation(&mut self, confirmation: Confirmation) {
        if self.confirmation.is_none() {
            self.confirmation = Some(confirmation);
        }
    }

    /// Every destructive System action is answered here, inside the current
    /// egui app. Native alerts can interrupt unrelated model work and can be
    /// raised by a lifecycle path; this modal exists only after a visible
    /// System control has staged a [`Confirmation`].
    fn confirmation_modal(&mut self, ctx: &egui::Context, ink: Ink) {
        let Some(confirmation) = self.confirmation.as_ref() else {
            return;
        };
        let (title, message, approve, cancel) = match confirmation {
            Confirmation::Disconnect { at, inlet } => (
                "DISCONNECT ELEMENTS?",
                format!("Remove the connection at inlet {inlet} of element {at:?}?"),
                "disconnect",
                "keep connection · Esc",
            ),
            Confirmation::RemoveElement(id) => (
                "REMOVE ELEMENT?",
                format!("Remove element {id:?} and its connections?"),
                "remove element",
                "keep element · Esc",
            ),
            Confirmation::StopModel => (
                "STOP MODEL?",
                "Stop the active model turn for this system?".to_string(),
                "stop model",
                "keep working · Esc",
            ),
            Confirmation::OpenSession(session) => (
                "LEAVE ACTIVE SYSTEM?",
                format!("Stop the current system's work and open '{}' ?", session.title),
                "open session",
                "stay here · Esc",
            ),
            Confirmation::FreshSession => (
                "LEAVE ACTIVE SYSTEM?",
                "Stop the current system's work and start a new session?".to_string(),
                "start new session",
                "stay here · Esc",
            ),
            Confirmation::ForgetSession(path) => (
                "DELETE SYSTEM SESSION?",
                format!("Permanently delete the saved session at {}?", path.display()),
                "delete session",
                "keep session · Esc",
            ),
            Confirmation::ClearSessions => (
                "DELETE ALL SYSTEM SESSIONS?",
                "Permanently delete every saved system session and stop work in the current system?"
                    .to_string(),
                "delete all",
                "keep sessions · Esc",
            ),
            Confirmation::CloseWindow => (
                "CLOSE SYSTEM?",
                "Close this window and stop work in the active system?".to_string(),
                "close system",
                "keep working · Esc",
            ),
        };
        let mut confirm = false;
        let mut cancel_confirmation = false;
        egui::Area::new("kaos_system_confirmation_backdrop".into())
            .order(egui::Order::Foreground)
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.painter()
                    .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(160));
                let _ = ui.allocate_rect(screen, egui::Sense::click());
            });
        let window = egui::Window::new(title)
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            // Fit the content: with vscroll off the window wraps the message
            // instead of stretching to the default 340x420 inner size, and the
            // max_size only bounds it when a message genuinely cannot fit.
            .max_size(egui::vec2(
                (ctx.screen_rect().width() - 64.0).max(180.0),
                (ctx.screen_rect().height() - 48.0).max(96.0),
            ))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.colored_label(ink.faint, message);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(egui::RichText::new(approve).color(ink.ink))
                        .clicked()
                    {
                        confirm = true;
                    }
                    if ui.button(cancel).clicked() {
                        cancel_confirmation = true;
                    }
                });
            });
        if let Some(window) = window {
            ctx.move_to_top(window.response.layer_id);
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel_confirmation = true;
        }
        if !confirm && !cancel_confirmation {
            return;
        }
        let confirmation = self.confirmation.take().expect("visible confirmation");
        if cancel_confirmation {
            if matches!(
                confirmation,
                Confirmation::OpenSession(_)
                    | Confirmation::FreshSession
                    | Confirmation::ForgetSession(_)
                    | Confirmation::ClearSessions
            ) {
                self.picker.reopen();
            }
            return;
        }
        match confirmation {
            Confirmation::Disconnect { at, inlet } => {
                self.snapshot();
                self.graph_mut().disconnect(at, inlet);
            }
            Confirmation::RemoveElement(id) => {
                self.snapshot();
                self.graph_mut().remove(id);
                self.canvas.selected = None;
                self.editing = None;
            }
            Confirmation::StopModel => {
                if self.pending.is_some() {
                    self.stop_pending();
                    self.chat
                        .say(Voice::Host, "interrupt requested · stopping Kaos");
                }
            }
            Confirmation::OpenSession(session) => self.open_session(*session),
            Confirmation::FreshSession => self.fresh_session(),
            Confirmation::ForgetSession(path) => self.forget_session(path),
            Confirmation::ClearSessions => self.clear_sessions(),
            Confirmation::CloseWindow => {
                self.close_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn poll_workers(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.running {
            if let Ok(outcome) = rx.try_recv() {
                self.running = None;
                self.landed(outcome);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        if let Some(rx) = &self.pending_activity {
            let mut latest = None;
            while let Ok(status) = rx.try_recv() {
                latest = Some(status);
            }
            if let Some(status) = latest {
                self.chat.activity(status);
            }
        }
        if let Some(rx) = &self.pending {
            if let Ok(reply) = rx.try_recv() {
                self.stop_pending();
                self.land(reply);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
    }

    fn edit_overlay(&mut self, ctx: &egui::Context, ink: Ink) {
        let Some(id) = self.editing else { return };
        match self.graph().node(id).cloned() {
            None => self.editing = None,
            Some(node) => {
                let at = self.canvas.editor_anchor(ctx, &node);
                let edits =
                    crate::ui::editor::show_scoped(ctx, self.graph(), id, at, ink, self.ui_id);
                if edits.iter().any(|e| {
                    !matches!(
                        e,
                        crate::ui::editor::Change::Close | crate::ui::editor::Change::Remove
                    )
                }) {
                    self.snapshot();
                }
                for edit in &edits {
                    match edit {
                        crate::ui::editor::Change::Close => {
                            self.editing = None;
                            self.canvas.selected = None;
                        }
                        crate::ui::editor::Change::Remove => {
                            self.request_confirmation(Confirmation::RemoveElement(id));
                        }
                        other => crate::ui::editor::apply(self.graph_mut(), id, other),
                    }
                }
            }
        }
    }

    /// Show the exact Rebis program, diagnostics, and language-derived cost.
    /// A system canvas is an authoring surface, not a second language; this
    /// window makes the executable artifact visible at every point.
    fn rebis_overlay(&mut self, ctx: &egui::Context, ink: Ink) {
        if !self.showing_rebis {
            return;
        }
        let built = self.system.build();
        let (source, diagnostics, price) = (built.source, built.diagnostics, built.price);
        // The envelope travels with the artifact. Somebody opening this
        // window is asking what this system *is*, and a contract nothing
        // ever shows is a contract nobody writes.
        let manifest = self.system.manifest.clone();
        let contract = self.system.contract.clone();
        let ceiling = self.system.profile.call_ceiling;
        egui::Window::new("The system")
            .id(self.ui_id.with("rebis-artifact"))
            .default_width(520.0)
            .default_height(460.0)
            .resizable(true)
            .open(&mut self.showing_rebis)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(&manifest.name).size(13.0).strong());
                if !manifest.description.is_empty() {
                    ui.label(
                        egui::RichText::new(&manifest.description)
                            .size(12.0)
                            .color(ink.dim),
                    );
                }
                if !contract.is_empty() || ceiling.is_some() {
                    for field in &contract.inputs {
                        ui.label(
                            egui::RichText::new(format!(
                                "takes {} — {}",
                                field.name, field.description
                            ))
                            .size(11.5)
                            .color(ink.faint),
                        );
                    }
                    for field in &contract.outputs {
                        ui.label(
                            egui::RichText::new(format!(
                                "gives {} — {}",
                                field.name, field.description
                            ))
                            .size(11.5)
                            .color(ink.faint),
                        );
                    }
                    for expectation in &contract.expectations {
                        ui.label(
                            egui::RichText::new(format!(
                                "expects {} — {}{}",
                                expectation.name,
                                expectation.description,
                                if expectation.required {
                                    ""
                                } else {
                                    " (advisory)"
                                }
                            ))
                            .size(11.5)
                            .color(ink.faint),
                        );
                    }
                    if let Some(ceiling) = ceiling {
                        ui.label(
                            egui::RichText::new(format!(
                                "refuses to run above {ceiling} proven call{}",
                                if ceiling == 1 { "" } else { "s" }
                            ))
                            .size(11.5)
                            .color(ink.faint),
                        );
                    }
                } else {
                    ui.label(
                        egui::RichText::new(
                            "no contract declared — ask the builder for one: it is what makes \
                             this system reusable by anyone but you",
                        )
                        .size(11.5)
                        .color(ink.faint),
                    );
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} guaranteed call{} · {} weighted",
                            price.fires,
                            if price.fires == 1 { "" } else { "s" },
                            price.weight
                        ))
                        .size(12.0)
                        .color(ink.price(price.fires)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("copy Rebis").clicked() {
                            ctx.copy_text(source.clone());
                        }
                    });
                });
                if diagnostics.is_empty() {
                    ui.label(
                        egui::RichText::new("validated by rebis_lang")
                            .size(11.5)
                            .color(ink.free),
                    );
                } else {
                    for diagnostic in &diagnostics {
                        ui.colored_label(ink.gold, diagnostic);
                    }
                }
                ui.separator();
                let mut visible = source;
                ui.add(
                    egui::TextEdit::multiline(&mut visible)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(18)
                        .interactive(false),
                );
            });
    }

    fn handle_picker(&mut self, ctx: &egui::Context, ink: Ink) {
        let pick = self.picker.show(ctx, ink);
        match pick {
            crate::ui::sessions::Pick::Open(session) => {
                if self.pending.is_some() || self.running.is_some() {
                    self.request_confirmation(Confirmation::OpenSession(session));
                } else {
                    self.open_session(*session);
                }
            }
            crate::ui::sessions::Pick::Fresh => {
                if self.pending.is_some() || self.running.is_some() {
                    self.request_confirmation(Confirmation::FreshSession);
                } else {
                    self.fresh_session();
                }
            }
            crate::ui::sessions::Pick::Forget(path) => {
                self.request_confirmation(Confirmation::ForgetSession(path));
            }
            crate::ui::sessions::Pick::ClearAll => {
                self.request_confirmation(Confirmation::ClearSessions);
            }
            crate::ui::sessions::Pick::Nothing => {}
        }
    }

    fn open_session(&mut self, session: crate::Session) {
        self.remember();
        self.stop_pending();
        self.running = None;
        self.chat.lines.clear();
        self.history.clear();
        self.resume(session);
    }

    fn fresh_session(&mut self) {
        self.remember();
        self.stop_pending();
        self.running = None;
        self.chat.lines.clear();
        self.history.clear();
        self.system = System::default();
        self.takes = crate::takes::Takes::default();
        self.session = crate::Session::default();
        self.canvas.selected = None;
        self.editing = None;
        self.opening_patch();
    }

    fn forget_session(&mut self, path: std::path::PathBuf) {
        let is_current = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem == self.session.id);
        if is_current {
            self.stop_pending();
            self.running = None;
            self.session = crate::Session::default();
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
                    crate::Session::forget_chat(id);
                }
                self.chat.say(Voice::Host, "forgotten");
            }
            Err(error) => self
                .chat
                .say(Voice::Host, format!("could not forget it: {error}")),
        }
        self.picker.reopen();
    }

    fn clear_sessions(&mut self) {
        self.stop_pending();
        self.running = None;
        self.session = crate::Session::default();
        match crate::Session::clear_all() {
            Ok(count) => self.chat.say(
                Voice::Host,
                format!(
                    "cleared {count} saved session{} · current floor remains open",
                    if count == 1 { "" } else { "s" }
                ),
            ),
            Err(error) => self.chat.say(Voice::Host, error),
        }
        self.picker.reopen();
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|input| input.viewport().close_requested())
            && !self.close_confirmed
            && (self.pending.is_some() || self.running.is_some())
        {
            self.request_confirmation(Confirmation::CloseWindow);
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let background_input =
            crate::ui::confirmation::BackgroundInput::new(ctx, self.confirmation.is_some());
        if let Some(rx) = &self.running {
            if let Ok(outcome) = rx.try_recv() {
                self.running = None;
                self.landed(outcome);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        if let Some(rx) = &self.pending_activity {
            let mut latest = None;
            while let Ok(status) = rx.try_recv() {
                latest = Some(status);
            }
            if let Some(status) = latest {
                self.chat.activity(status);
            }
        }
        if let Some(rx) = &self.pending {
            if let Ok(reply) = rx.try_recv() {
                self.stop_pending();
                self.land(reply);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        let ink = if self.light {
            Ink::light()
        } else {
            Ink::dark()
        };
        let mut intents = Vec::new();

        egui::TopBottomPanel::top("bar")
            .default_height(27.0)
            .height_range(27.0..=100.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(egui::RichText::new("KAOS SYSTEM").size(12.5).strong());
                    ui.separator();
                    let price = self.system.build().price;
                    let busy = self.running.is_some();
                    let label = if busy {
                        "running…".to_string()
                    } else if price.fires == 0 {
                        "run".to_string()
                    } else {
                        format!("run · {} calls", price.fires)
                    };
                    if ui
                        .add_enabled(!busy, egui::Button::new(label))
                        .on_hover_text(
                            "A floor: it may spend more than this and never less. Nothing fires \
                             until the patch typechecks and fits the ceiling.",
                        )
                        .clicked()
                    {
                        intents.push(Intent::Run);
                    }
                    if ui
                        .button("sessions")
                        .on_hover_text("everything you have built, this project's work first")
                        .clicked()
                    {
                        self.picker.reopen();
                    }
                    if ui.button("keep as rack").clicked() {
                        intents.push(Intent::Publish);
                    }
                    if ui.button("undo").clicked() {
                        if let Some(previous) = self.history.pop() {
                            self.system = previous;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(if self.light { "dark" } else { "light" })
                            .clicked()
                        {
                            self.light = !self.light;
                            self.restyle(ctx);
                            // Written through to the host, so every kaos
                            // surface agrees rather than each keeping its
                            // own idea of the theme.
                            let _ = self
                                .settings
                                .set("theme", if self.light { "light" } else { "dark" });
                        }
                        if ui
                            .selectable_label(self.showing_settings, "settings")
                            .clicked()
                        {
                            self.showing_settings = !self.showing_settings;
                        }
                        let model = self.settings.effective("KAOS_MODEL");
                        ui.label(
                            egui::RichText::new(if model.is_empty() {
                                "no model set".to_string()
                            } else {
                                model
                            })
                            .size(12.0)
                            .color(ink.faint),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| self.workspace_panels(ui, ink, &mut intents));

        // The editor for whatever is selected, anchored beside it.
        if let Some(id) = self.editing {
            match self.graph().node(id).cloned() {
                None => self.editing = None,
                Some(node) => {
                    let at = self.canvas.editor_anchor(ctx, &node);
                    let edits =
                        crate::ui::editor::show_scoped(ctx, self.graph(), id, at, ink, self.ui_id);
                    let touching = edits.iter().any(|e| {
                        !matches!(
                            e,
                            crate::ui::editor::Change::Close | crate::ui::editor::Change::Remove
                        )
                    });
                    if touching {
                        self.snapshot();
                    }
                    for edit in &edits {
                        match edit {
                            crate::ui::editor::Change::Close => {
                                self.editing = None;
                                self.canvas.selected = None;
                            }
                            crate::ui::editor::Change::Remove => {
                                self.request_confirmation(Confirmation::RemoveElement(id));
                            }
                            other => crate::ui::editor::apply(self.graph_mut(), id, other),
                        }
                    }
                }
            }
        }

        // The picker, over everything.
        self.handle_picker(ctx, ink);

        if !ctx.wants_keyboard_input()
            && ctx
                .input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
        {
            if let Some(id) = self.canvas.selected {
                intents.push(Intent::Remove(id));
            }
        }
        // Standalone, this crate owns the run. A `/run` the builder asked for
        // becomes the same intent a person's button press makes, so both go
        // through the same gates in `crate::run`.
        if std::mem::take(&mut self.wants_run) {
            intents.push(Intent::Run);
        }
        self.apply(intents);
        drop(background_input);
        self.confirmation_modal(ctx, ink);
    }
}

#[cfg(test)]
mod api_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_embedded_studio_exposes_state_run_and_confirmation_gates() {
        let ctx = egui::Context::default();
        let mut app = App::embedded(&ctx, None);
        let state = app.api_state();
        assert_eq!(
            state["system"]["program"]["Graph"]["nodes"]
                .as_array()
                .map(Vec::len),
            Some(4)
        );
        assert!(state["source"]
            .as_str()
            .is_some_and(|source| !source.is_empty()));

        let (validated, events) = app.api_control(&json!({"action":"validate"})).unwrap();
        assert!(validated["clean"].is_boolean());
        assert!(events.is_empty());

        let (run, events) = app.api_control(&json!({"action":"run"})).unwrap();
        assert_eq!(run["status"], "awaiting_launch_settings");
        assert!(matches!(events.as_slice(), [HostEvent::RequestRun(_)]));

        let remove = serde_json::to_value(Edit::Remove {
            at: Target::Id(app.graph().nodes[0].id),
        })
        .unwrap();
        let (staged, events) = app
            .api_control(&json!({"action":"edit","edits":[remove]}))
            .unwrap();
        assert_eq!(staged["status"], "awaiting_confirmation");
        assert!(events.is_empty());
        assert!(app.api_confirmation_pending());
        assert!(app.api_control(&json!({"action":"undo"})).is_err());
    }
}
