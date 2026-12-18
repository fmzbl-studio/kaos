//! Typed visual projection of Kaos's non-Rebis terminal capabilities.
//!
//! Native visual surfaces (chat, source, runs, sigils, settings) are opened by
//! the editor. Everything that is intrinsically a Kaos rite—code, cast,
//! conclave, inspection, models, help, and credentials—uses this one streamed
//! task desk and the shared process supervisor.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kaos_core::chat::{EMPTY_TURN_NOTICE, STOPPED_MARK};
use kaos_core::retained::RetainedLog;
use kaos_core::run_model::{Lane, State};

use crate::process::{Event, Job, Launch};
use crate::runs::kaos_executable;

const MAX_TASK_HISTORY: usize = 256;
const MAX_ATTACHMENTS: usize = 16;
const MAX_ATTACHMENT_BYTES: usize = 2 * 1024 * 1024;
const MAX_ATTACHMENT_TOTAL_BYTES: usize = 8 * 1024 * 1024;
// Different desks (God, ordinary chats, detached windows) can each have task
// #1. Their mailboxes must remain distinct even inside the same process.
static NEXT_INBOX: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Capabilities represented by native visual documents rather than a command
/// subprocess.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Surface {
    Mandala,
    Chat,
    Source,
    Runs,
    Sigils,
    Settings,
}

impl Surface {
    pub(crate) const ALL: [Self; 6] = [
        Self::Mandala,
        Self::Chat,
        Self::Source,
        Self::Runs,
        Self::Sigils,
        Self::Settings,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Mandala => "mandala",
            Self::Chat => "chat & sessions",
            Self::Source => "Rebis source",
            Self::Runs => "runs",
            Self::Sigils => "sigils",
            Self::Settings => "settings",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Chat,
    Code,
    Cast,
    Conclave,
    Scry,
    Roster,
    Egregore,
    Models,
    AuthStatus,
    AuthSet,
    AuthForget,
    Help,
    /// A multiverse ritual, cast in the background from the Multiverse tab's
    /// own "Run in background" tickbox. Not in `ALL`: it carries an already
    /// planned `Casting`, not a free-form intent, so it has no place in the
    /// manual "NEW KAOS ACTION" form.
    Universe,
    /// The background universe host: `kaos pleroma run`, kept alive from the
    /// Multiverse tab's "Keep it running" tickbox. Not in `ALL` for the same
    /// reason as `Universe` — it is a scope somebody ticked, not an intent
    /// anybody types here — and unlike every other task it is expected to run
    /// until it is switched off rather than to finish.
    Host,
}

impl Kind {
    pub(crate) const ALL: [Self; 12] = [
        Self::Code,
        Self::Cast,
        Self::Conclave,
        Self::Scry,
        Self::Roster,
        Self::Egregore,
        Self::Models,
        Self::AuthStatus,
        Self::AuthSet,
        Self::AuthForget,
        Self::Help,
        Self::Chat,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Chat => "chat intent",
            Self::Code => "code / work",
            Self::Cast => "cast",
            Self::Conclave => "conclave",
            Self::Scry => "scry",
            Self::Roster => "roster",
            Self::Egregore => "egregore",
            Self::Models => "models",
            Self::AuthStatus => "credential status",
            Self::AuthSet => "store credential",
            Self::AuthForget => "forget credential",
            Self::Help => "help",
            Self::Universe => "multiverse ritual",
            Self::Host => "universe host",
        }
    }

    pub(crate) const fn needs_intent(self) -> bool {
        matches!(
            self,
            Self::Chat | Self::Code | Self::Cast | Self::Conclave | Self::Scry
        )
    }

    pub(crate) const fn may_use_tools(self) -> bool {
        matches!(self, Self::Chat | Self::Code)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ToolAccess {
    Ask,
    EditsOnly,
    Shell,
}

impl ToolAccess {
    const fn env(self) -> &'static str {
        match self {
            Self::Ask | Self::EditsOnly => "0",
            Self::Shell => "1",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Attachment {
    pub(crate) path: PathBuf,
    pub(crate) bytes: usize,
    text: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Task {
    pub(crate) id: u64,
    pub(crate) kind: Kind,
    pub(crate) label: String,
    pub(crate) state: State,
    pub(crate) lane: Lane,
    pub(crate) output: RetainedLog,
    pub(crate) queued_at: Instant,
    pub(crate) started_at: Option<Instant>,
    pub(crate) elapsed: Option<Duration>,
    command: Vec<String>,
    stdin: Option<String>,
    env: Vec<(String, String)>,
    session: Option<String>,
    delivered: bool,
    /// Where a message typed while this task is running is left for it.
    ///
    /// Held on the task rather than derived on demand, because it has to name
    /// the file the CHILD was told about: recomputing it later from a counter
    /// that has moved on would write to a path nothing is reading.
    inbox: Option<PathBuf>,
    /// The registry record of this task's process, when it was launched into
    /// the BACKGROUND rather than as a child of this window.
    ///
    /// A window's own child dies with the window — `Job`'s `Drop` kills it, and
    /// deliberately, so an abandoned tab cannot leave model and tool
    /// descendants running invisibly. That is right for a task somebody is
    /// watching and wrong for a conversation left to work: closing the window
    /// took the turn AND its stream, so reopening showed the question with
    /// nothing underneath and no way to learn what had happened.
    ///
    /// A background task is detached instead. It has no pipe here, so its
    /// output is read from the registry log (see `drain_detached`), its control
    /// goes through the registry by pid, and a window opening later can
    /// re-attach to it by id — which is what makes it resumable rather than
    /// merely surviving.
    pub(crate) detached: Option<String>,
    /// Bytes of the detached log already folded into `output`.
    log_read: u64,
    /// The file this task's prompt was written to, when it was detached.
    ///
    /// A detached process cannot be handed a pipe, so its stdin is a file — see
    /// [`kaos_core::processes::spawn_detached_reading`]. Kept so the same turn
    /// can be launched again from the same prompt without the caller having to
    /// still be holding it.
    stdin_path: Option<PathBuf>,
}

impl Task {
    /// The conversation this task is a turn of, when it has one.
    ///
    /// A chat task carries the session it was launched into so the actions
    /// tab can hand its row to the chat pane that is already showing that
    /// conversation instead of opening a second view of it.
    pub(crate) fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    pub(crate) fn elapsed(&self) -> Duration {
        self.elapsed
            .unwrap_or_else(|| self.started_at.unwrap_or(self.queued_at).elapsed())
    }

    pub(crate) fn timer(&self) -> String {
        let elapsed = self.elapsed();
        kaos_core::run_model::clock(elapsed)
    }
}

pub(crate) struct Desk {
    #[cfg(test)]
    pub(crate) test_program: Option<PathBuf>,
    pub(crate) tasks: Vec<Task>,
    jobs: Vec<Job>,
    next_id: u64,
    pub(crate) selected: Option<u64>,
    pub(crate) kind: Kind,
    pub(crate) intent: String,
    pub(crate) path: String,
    pub(crate) quorum: usize,
    pub(crate) gate: String,
    pub(crate) lane: Lane,
    pub(crate) tools: ToolAccess,
    pub(crate) notice: Option<String>,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) attachment_path: String,
    pub(crate) provider: String,
    pub(crate) secret: String,
    /// Per session, what a finished turn left unread in its inbox. Drained by
    /// [`Desk::take_unread`].
    unread: Vec<(String, Vec<String>)>,
    progress: std::collections::BTreeMap<u64, crate::progress::Progress>,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            #[cfg(test)]
            test_program: None,
            tasks: Vec::new(),
            jobs: Vec::new(),
            unread: Vec::new(),
            progress: std::collections::BTreeMap::new(),
            next_id: 1,
            selected: None,
            kind: Kind::Code,
            intent: String::new(),
            path: ".".to_string(),
            quorum: 1,
            gate: String::new(),
            lane: Lane::Serial,
            tools: ToolAccess::Ask,
            notice: None,
            attachments: Vec::new(),
            attachment_path: String::new(),
            provider: "openrouter".to_string(),
            secret: String::new(),
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        for job in self.jobs.drain(..) {
            job.kill();
        }
    }
}

impl Desk {
    /// Plant a finished chat turn on the desk, as if its child had just ended.
    /// Test-only: it lets a test drive the reply-delivery path without
    /// launching a model.
    #[cfg(test)]
    pub(crate) fn plant_finished_chat(&mut self, session: &str) {
        let id = self.next_id;
        self.next_id += 1;
        self.tasks.push(Task {
            id,
            kind: Kind::Chat,
            label: Kind::Chat.label().to_string(),
            state: State::Complete,
            lane: Lane::Parallel,
            output: RetainedLog::default(),
            queued_at: Instant::now(),
            started_at: Some(Instant::now()),
            elapsed: Some(Duration::from_secs(1)),
            command: Vec::new(),
            stdin: None,
            env: Vec::new(),
            session: Some(session.to_string()),
            delivered: false,
            inbox: None,
            detached: None,
            log_read: 0,
            stdin_path: None,
        });
    }

    /// Plant a task of any kind, as if the desk had launched it. Test-only:
    /// `open_task` reads fields that belong to this file — the session, the
    /// process the task was stamped with — and a test routing a clicked row
    /// needs a task that carries them without launching a model.
    #[cfg(test)]
    pub(crate) fn plant(
        &mut self,
        kind: Kind,
        session: Option<&str>,
        detached: Option<&str>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.tasks.push(Task {
            id,
            kind,
            label: kind.label().to_string(),
            state: State::Complete,
            lane: Lane::Parallel,
            output: RetainedLog::default(),
            queued_at: Instant::now(),
            started_at: Some(Instant::now()),
            elapsed: Some(Duration::from_secs(1)),
            command: Vec::new(),
            stdin: None,
            env: Vec::new(),
            session: session.map(str::to_string),
            delivered: true,
            inbox: None,
            detached: detached.map(str::to_string),
            log_read: 0,
            stdin_path: None,
        });
        id
    }

    /// Copy the visible task state for a detached viewport.
    ///
    /// Process jobs remain owned by the main editor. The detached Actions tab
    /// therefore starts with the retained task history and can launch its own
    /// work without creating a second owner for an existing child.
    pub(crate) fn snapshot(&self) -> Self {
        Self {
            #[cfg(test)]
            test_program: self.test_program.clone(),
            tasks: self.tasks.clone(),
            jobs: Vec::new(),
            // Belongs to the desk that owns the children. A snapshot that
            // copied it would hand the same messages back twice.
            unread: Vec::new(),
            progress: std::collections::BTreeMap::new(),
            next_id: self.next_id,
            selected: self.selected,
            kind: self.kind,
            intent: self.intent.clone(),
            path: self.path.clone(),
            quorum: self.quorum,
            gate: self.gate.clone(),
            lane: self.lane,
            tools: self.tools,
            notice: self.notice.clone(),
            attachments: self.attachments.clone(),
            attachment_path: self.attachment_path.clone(),
            provider: self.provider.clone(),
            secret: self.secret.clone(),
        }
    }

    pub(crate) fn submit_current(&mut self, cwd: &Path) -> Option<u64> {
        let kind = self.kind;
        if kind.needs_intent() && self.intent.trim().is_empty() {
            self.notice = Some(format!("{} needs an intent", kind.label()));
            return None;
        }
        let context = self.with_attachments(&self.intent);
        let (command, stdin) = self.command(kind, context);
        let needs_permission = kind.may_use_tools() && self.tools == ToolAccess::Ask;
        Some(self.enqueue(
            kind,
            command,
            stdin,
            Vec::new(),
            None,
            needs_permission,
            cwd,
            false,
        ))
    }

    // Eight arguments, and each one is a separate decision the caller has
    // already made — session, resume, model, knowledge, auto, authority. A
    // parameter struct would move the same eight names one line up and give
    // the reader an extra type to hold; it would not make any of them
    // optional or related.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn submit_chat(
        &mut self,
        intent: String,
        session: String,
        resume: bool,
        cwd: &Path,
        model: Option<String>,
        knowledge: bool,
        auto: bool,
        authority: kaos_core::authority::Authority,
        background: bool,
    ) -> u64 {
        let input = self.with_attachments(&intent);
        let env = chat_env(
            &session,
            resume,
            model.as_deref(),
            knowledge,
            auto,
            authority,
        );
        // A chat runs immediately: it is a conversation, and whether the agent
        // may actually use tools is already carried to it by `KAOS_ALLOW_TOOLS`
        // (via the tool-access env, `0` under the default `Ask`). Gating the
        // whole task on a permission the Chat tab can't grant would just leave
        // every message parked in `AwaitingPermission`, so the bot never
        // answers.
        self.enqueue(
            Kind::Chat,
            vec!["code".to_string()],
            Some(input),
            env,
            Some(session),
            false,
            cwd,
            background,
        )
    }

    /// Launch one direct agent turn with explicit context and full authority.
    #[allow(clippy::too_many_arguments)] // Mirrors the complete queued agent request.
    /// One turn of a program Angel: `kaos perform` runs its program on the
    /// charge (given on stdin) and prints the answer, which becomes the
    /// turn's reply exactly as a chat turn's does.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn submit_god_program(
        &mut self,
        charge: &str,
        session: String,
        model: &str,
        universe_root: &Path,
        god: &str,
        being: &str,
        program: &Path,
        cwd: &Path,
    ) -> u64 {
        let scope = universe_root.parent().unwrap_or(universe_root);
        self.enqueue(
            Kind::Chat,
            vec![
                "perform".into(),
                "--universe-root".into(),
                universe_root.display().to_string(),
                "--god".into(),
                god.to_string(),
                "--being".into(),
                being.to_string(),
                "--model".into(),
                model.to_string(),
                "--program".into(),
                program.display().to_string(),
            ],
            Some(charge.to_string()),
            multiverse_agent_env(scope),
            Some(session),
            false,
            cwd,
            false,
        )
    }

    // Keep the launch parameters explicit at this process boundary.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn submit_god_agent(
        &mut self,
        prompt: String,
        session: String,
        model: &str,
        think: kaos_core::think::Think,
        cwd: &Path,
        trace: &Path,
        requests: Option<&Path>,
        auto: bool,
        hints: Vec<(String, String)>,
        memdex: &Path,
        universe_root: &Path,
    ) -> Result<u64, String> {
        // The manager emits orchestration requests; workers carry out tasks.
        // Every turn carries its context explicitly, including after a restart.
        let full_machine_access = kaos_agent::inference::full_machine_access();
        let allow_sudo = full_machine_access || kaos_agent::inference::multiverse_sudo_allowed();
        let manager = requests.is_some();
        let mut env = chat_env(
            &session,
            false,
            Some(model),
            false,
            auto,
            if manager && !allow_sudo {
                kaos_core::authority::Authority::Answer
            } else {
                kaos_core::authority::Authority::Commands
            },
        );
        env.extend([
            ("KAOS_THINK".into(), think.label().into()),
            ("KAOS_GOD_AGENT".into(), "1".into()),
            (
                "KAOS_GOD_REQUEST_DIR".into(),
                requests
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            (
                "KAOS_ALLOW_SUDO".into(),
                if allow_sudo { "1" } else { "0" }.into(),
            ),
            ("KAOS_LOAD_ANYWHERE".into(), "1".into()),
            (
                "KAOS_FULL_MACHINE_ACCESS".into(),
                if full_machine_access { "1" } else { "0" }.into(),
            ),
            ("KAOS_GOD_TRACE_PATH".into(), trace.display().to_string()),
            // The universe memory the prompt indexes: its keys resolve in the
            // agent's own `recall`.
            (
                kaos_core::memdex::STORES_ENV.into(),
                memdex.display().to_string(),
            ),
            (
                kaos_agent::inference::SCOPE_ENV.into(),
                universe_root
                    .parent()
                    .unwrap_or(universe_root)
                    .display()
                    .to_string(),
            ),
        ]);
        // Always set, empty when nothing is granted: an unset key would let a
        // worker inherit an allowance from the environment of this window.
        let hinted = !hints.is_empty();
        env.extend(hints);
        if !hinted {
            env.extend([
                ("KAOS_HINTS".into(), String::new()),
                ("KAOS_HINT_MODEL".into(), String::new()),
            ]);
        }
        // Fresh provider sessions prevent a hidden provider transcript from
        // disagreeing with the context tree shown in the workspace.
        // Explicit empties also override a parent KAOS_SESSION inherited by
        // the visual application. Omitting a key would still inherit it.
        for (key, value) in &mut env {
            if key == "KAOS_SESSION" {
                value.clear();
            }
            if key == "KAOS_RESUME" {
                *value = "0".into();
            }
        }
        let id = self.enqueue(
            Kind::Chat,
            vec!["code".into()],
            Some(prompt),
            env,
            Some(session),
            false,
            cwd,
            false,
        );
        let task = self.tasks.iter_mut().find(|task| task.id == id).unwrap();
        if task.state == State::Cancelled && task.started_at.is_none() {
            // No turn was submitted. Leave its messages with the workspace and
            // suppress a synthetic reply that would retire a later retry.
            task.delivered = true;
            return Err(task.output.iter().cloned().collect::<Vec<_>>().join("\n"));
        }
        Ok(id)
    }

    /// Apply an already-consented multiverse ritual as a background task.
    ///
    /// The Multiverse tab's own `Request::Cast` re-plays the casting in
    /// process, on the Cosmos's own thread, which is right for something
    /// somebody is watching. This is the other half — the same rites, applied
    /// by re-planning the same source through `kaos pleroma cast`, the exact
    /// path the terminal already uses to apply a ritual outside a live
    /// conversation. It starts immediately: ticking "background" is the
    /// decision to run it now, not to queue it behind this desk's serial
    /// lane or a tool-authority prompt neither applies to a ritual.
    /// `model` is the mind the beings the cast brings forth are given when no
    /// other is named: see `Studio::abraxas_model`.
    pub(crate) fn submit_universe_cast(
        &mut self,
        casting: &kaos_universe::ritual::Casting,
        multiverse: &str,
        registry: &Path,
        cwd: &Path,
        model: &str,
    ) -> Result<u64, String> {
        let mut command = vec![
            "universe".to_string(),
            "cast".to_string(),
            "-".to_string(),
            "--yes".to_string(),
            // Consent was given in the visual acceptance tray. Apply
            // God-scoped workspace rites through the locked background host;
            // the ordinary terminal route deliberately only queues them.
            "--headless".to_string(),
            "--mv".to_string(),
            multiverse.to_string(),
            "--in".to_string(),
            casting.universe.clone(),
        ];
        // Only a plan that belongs to a God names one.
        if !casting.god.trim().is_empty() {
            command.extend(["--god".to_string(), casting.god.clone()]);
        }
        let mut env = multiverse_agent_env(registry);
        env.push(("KAOS_MODEL".to_string(), model.to_string()));
        let id = self.enqueue(
            Kind::Universe,
            command,
            Some(casting.source.clone()),
            env,
            None,
            false,
            cwd,
            true,
        );
        let task = self
            .tasks
            .iter()
            .find(|task| task.id == id)
            .expect("the task that was just submitted is retained");
        if task.state == State::Running {
            Ok(id)
        } else {
            let detail = task
                .output
                .iter()
                .last()
                .cloned()
                .unwrap_or_else(|| task.state.label(false).to_string());
            Err(format!("background task #{id} did not start: {detail}"))
        }
    }

    /// Keep a universe — or a whole multiverse — running with nothing open.
    ///
    /// The host is `kaos pleroma run` and nothing else: the same process a
    /// shell starts, detached, so it outlives this window and is the same row
    /// in `kaos ps` either way. It appears here as a task because that is where
    /// a person looks for what this window set going, and because its log is
    /// then the log of every rite it has applied.
    /// `model` is the mind the Gods and beings it brings forth are given when
    /// no other is named: see `Studio::abraxas_model`.
    pub(crate) fn submit_universe_host(
        &mut self,
        scope: &kaos_universe::host::Scope,
        registry: Option<&Path>,
        cwd: &Path,
        model: &str,
    ) -> u64 {
        let mut env = registry.map_or_else(Vec::new, multiverse_agent_env);
        env.push(("KAOS_MODEL".to_string(), model.to_string()));
        self.enqueue(
            Kind::Host,
            kaos_universe::host::argv(scope, Duration::from_secs(kaos_universe::host::EVERY)),
            None,
            env,
            None,
            false,
            cwd,
            true,
        )
    }

    pub(crate) fn pause_session(&self, session: &str, paused: bool) -> bool {
        self.tasks
            .iter()
            .filter(|task| task.session.as_deref() == Some(session) && !task.state.terminal())
            .any(|task| {
                self.jobs
                    .iter()
                    .find(|job| job.id == task.id)
                    .is_some_and(|job| job.signal(if paused { "-STOP" } else { "-CONT" }))
            })
    }

    /// The registry record of the background turn a task is running, if it is.
    ///
    /// Read by the chat pane so the conversation can write down the handle it
    /// needs to find this turn again after the window closes.
    pub(crate) fn detached_process(&self, id: u64) -> Option<&str> {
        self.tasks
            .iter()
            .find(|task| task.id == id)
            .and_then(|task| task.detached.as_deref())
    }

    /// Take over a background chat turn started by an earlier window.
    ///
    /// The other half of what makes a background turn resumable: the process
    /// kept working and kept writing, and this is a window arriving afterwards
    /// and reading it. The log is read from the START — this desk has none of
    /// it — so the stream the reader sees is the whole turn, not the tail that
    /// happened to arrive after they got back.
    ///
    /// Answers the task id, or `None` when the record is unknown to the
    /// registry (reaped, or from a machine this session was copied from), which
    /// the caller reads as "there is nothing left to attach to".
    pub(crate) fn adopt_chat(&mut self, session: &str, process: &str) -> Option<u64> {
        if let Some(task) = self
            .tasks
            .iter()
            .find(|task| task.detached.as_deref() == Some(process))
        {
            return Some(task.id);
        }
        let record = kaos_core::processes::get(process)?;
        self.prune_history();
        let id = self.next_id;
        self.next_id += 1;
        self.tasks.push(Task {
            id,
            kind: Kind::Chat,
            label: format!("{} \u{00b7} background", Kind::Chat.label()),
            // Alive means the turn is still being worked on. Ended means it
            // finished while nothing was watching, and its log is the answer —
            // which `poll` will deliver to the transcript on the next pass,
            // exactly as it would for a turn that landed with the window open.
            state: if record.alive() {
                State::Running
            } else {
                State::Complete
            },
            lane: Lane::Parallel,
            output: RetainedLog::default(),
            queued_at: Instant::now(),
            started_at: Some(Instant::now()),
            elapsed: None,
            command: Vec::new(),
            stdin: None,
            env: Vec::new(),
            session: Some(session.to_string()),
            delivered: false,
            // No inbox: this desk never told that child about one, so a message
            // left in a path invented here would be read by nobody.
            inbox: None,
            detached: Some(process.to_string()),
            log_read: 0,
            stdin_path: None,
        });
        self.selected = Some(id);
        Some(id)
    }

    pub(crate) fn submit_auth(&mut self, kind: Kind) -> Option<u64> {
        let output: RetainedLog = match kind {
            Kind::AuthStatus => kaos_agent::auth::status()
                .into_iter()
                .map(|(provider, variable, live, saved)| {
                    format!(
                        "{provider:<11} {:<5} {variable}{}",
                        if live { "set" } else { "unset" },
                        if saved { " (stored)" } else { "" }
                    )
                })
                .collect::<Vec<_>>(),
            Kind::AuthSet if !self.provider.trim().is_empty() && !self.secret.is_empty() => {
                let secret = std::mem::take(&mut self.secret);
                vec![
                    match kaos_agent::auth::store(self.provider.trim(), &secret) {
                        Ok((variable, path)) => {
                            format!("{variable} stored in {}", path.display())
                        }
                        Err(error) => format!("could not store credential: {error}"),
                    },
                ]
            }
            Kind::AuthForget if !self.provider.trim().is_empty() => {
                vec![match kaos_agent::auth::forget(self.provider.trim()) {
                    Ok(variable) => format!("forgot {variable}"),
                    Err(error) => format!("could not forget credential: {error}"),
                }]
            }
            Kind::AuthSet => {
                self.notice = Some("provider and key are required".to_string());
                return None;
            }
            Kind::AuthForget => {
                self.notice = Some("provider is required".to_string());
                return None;
            }
            _ => return None,
        }
        .into();
        self.prune_history();
        let id = self.next_id;
        self.next_id += 1;
        self.tasks.push(Task {
            id,
            kind,
            label: kind.label().to_string(),
            state: State::Complete,
            lane: Lane::Serial,
            output,
            queued_at: Instant::now(),
            started_at: Some(Instant::now()),
            elapsed: Some(Duration::ZERO),
            command: Vec::new(),
            stdin: None,
            env: Vec::new(),
            session: None,
            delivered: true,
            // Nothing to say to it: this one is already complete.
            inbox: None,
            detached: None,
            log_read: 0,
            stdin_path: None,
        });
        self.selected = Some(id);
        Some(id)
    }

    #[allow(clippy::too_many_arguments)]
    /// A chat turn already in flight for `session`, with no child behind it:
    /// what a test streams lines into to watch the window draw them.
    #[cfg(test)]
    pub(crate) fn test_streaming(&mut self, session: &str) -> u64 {
        // Nothing may actually run: the test drives the stream itself.
        self.test_program = Some(PathBuf::from("/nonexistent/kaos-test-stream"));
        let id = self.enqueue(
            Kind::Chat,
            vec!["chat".into()],
            None,
            Vec::new(),
            Some(session.to_string()),
            false,
            Path::new("."),
            false,
        );
        for job in self.jobs.iter().filter(|job| job.id == id) {
            job.kill();
        }
        self.jobs.retain(|job| job.id != id);
        let task = self.tasks.iter_mut().find(|task| task.id == id).unwrap();
        task.state = State::Running;
        task.started_at = Some(Instant::now());
        task.output.clear();
        id
    }

    /// One more line of a test turn's stream.
    #[cfg(test)]
    pub(crate) fn test_line(&mut self, id: u64, line: &str) {
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) {
            task.output.push(line.to_string());
        }
    }

    // Queue entries carry the subprocess launch settings as separate fields.
    #[allow(clippy::too_many_arguments)]
    fn enqueue(
        &mut self,
        kind: Kind,
        command: Vec<String>,
        stdin: Option<String>,
        mut env: Vec<(String, String)>,
        session: Option<String>,
        needs_permission: bool,
        cwd: &Path,
        background: bool,
    ) -> u64 {
        self.prune_history();
        let id = self.next_id;
        self.next_id += 1;
        // Defaults, not overrides — never overwrite a name the caller already
        // stated. `env` is a plain `Vec` applied via `Command::envs`, which
        // resolves a repeated key to whichever entry comes LAST, so
        // unconditionally pushing the configured value here always came after
        // `submit_chat`'s own push and so always won: the per-conversation
        // picker recorded a choice, the child ran on the global setting anyway,
        // and the two disagreed silently.
        //
        // Every name, not only the model. Stated first and defaulted second is
        // the only order that lets a caller be specific about one of them
        // without restating the rest, and it closes the same hole for
        // `KAOS_THINK` and the two below before anything reaches through it.
        let mut default = |key: &str, value: String| {
            if !env.iter().any(|(existing, _)| existing == key) {
                env.push((key.to_string(), value));
            }
        };
        // Resolved: a child inherits the MIND the setting names, not the role
        // word — so `KAOS_MODEL = chaos:expert` launches conversations on the
        // same mind a program asking for the role gets.
        default("KAOS_MODEL", kaos_agent::provider::global_model());
        // The level's own name. `1`/`0` would flatten a configured `low` or
        // `max` into a plain boolean on the way to the child, so a chat launched
        // from here would silently deliberate at a different effort than the one
        // the setting names.
        default("KAOS_THINK", kaos_core::config::think().label().to_string());
        default("KAOS_ALLOW_TOOLS", self.tools.env().to_string());
        default("KAOS_FOLD", "1".to_string());
        // Ticking "background" IS the authorisation to run now — the same
        // argument `Runs::detach` already makes for a background run. A task
        // that would otherwise wait on a tool-authority prompt has no such
        // prompt once it is headless, so gating it on one left it parked in
        // `AwaitingPermission` forever with nothing watching to answer it.
        let needs_permission = needs_permission && !background;
        let state = if needs_permission {
            State::AwaitingPermission
        } else {
            State::Queued
        };
        let label = format!(
            "{} · {}",
            kind.label(),
            command
                .iter()
                .skip(1)
                .find(|part| !part.trim().is_empty())
                .map_or("", String::as_str)
        );
        // A conversation is the one kind of task somebody talks to while it
        // runs, so it is the one kind that gets an inbox. A `/models` listing
        // has nothing to say to and no boundary to say it at.
        let inbox = (kind == Kind::Chat).then(|| {
            let sequence = NEXT_INBOX.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "kaos-visual-inbox-{}-{id}-{sequence}",
                std::process::id()
            ));
            // A stale file from a previous process with the same pid would be
            // read by this child as things the person said to IT.
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(path.with_extension("taking"));
            path
        });
        if let Some(path) = &inbox {
            env.push((
                kaos_core::inbox::PATH_ENV.to_string(),
                path.display().to_string(),
            ));
        }
        // A background task's prompt goes to a file, because a detached process
        // cannot be handed a pipe — see
        // `kaos_core::processes::spawn_detached_reading`. Written here rather
        // than in `start` so a task that waits in the lane still has its prompt
        // safely on disk, and so `start` needs nothing but the path.
        let stdin_path = background
            .then(|| {
                let path = std::env::temp_dir().join(format!(
                    "kaos-visual-task-{}-{id}.stdin",
                    std::process::id()
                ));
                let written = stdin.as_deref().unwrap_or_default();
                std::fs::write(&path, written).ok().map(|()| path)
            })
            .flatten();
        self.tasks.push(Task {
            id,
            kind,
            label,
            state,
            // Conversations and Universe-owned background work run in the
            // parallel lane, whatever the Actions tab's radio happens to say.
            //
            // `self.lane` is that radio — form state belonging to a tab which
            // deliberately excludes `Kind::Chat` from its own picker, so a chat
            // could never set it and inherited it anyway. It defaults to
            // `Serial`, and `start_ready` runs one serial task at a time, so
            // opening a second conversation left it Queued behind the first: two
            // chats at once did not work, and nothing on the Chat tab could say
            // otherwise.
            //
            // The serial lane is for work that contends — two coding agents in
            // one checkout. Two conversations do not: separate sessions,
            // separate inboxes, separate children, and `poll` already routes
            // every line by job id.
            //
            // A cast submitted by Abraxas is detached and starts immediately;
            // stamping its row Serial made the Actions tab claim it was
            // sequenced even though it never entered that queue. A universe
            // host is parallel for a harder reason: it is the one task that
            // never finishes. In the serial lane a running host would hold
            // that lane for as long as it is switched on, and every `code`
            // queued behind it would wait forever.
            lane: if matches!(kind, Kind::Chat | Kind::Universe | Kind::Host) {
                kaos_core::run_model::Lane::Parallel
            } else {
                self.lane
            },
            output: RetainedLog::default(),
            queued_at: Instant::now(),
            started_at: None,
            elapsed: None,
            command,
            stdin,
            env,
            session,
            delivered: false,
            inbox,
            detached: None,
            log_read: 0,
            stdin_path,
        });
        self.selected = Some(id);
        if needs_permission {
            self.notice = Some(format!("task #{id} needs edits-only or shell authority"));
        } else if background {
            // Runs now, whatever the serial lane is doing — a background task
            // does not contend with this desk's own children for it.
            self.start(id, cwd);
        } else {
            self.start_ready(cwd);
        }
        id
    }

    fn command(&self, kind: Kind, intent: String) -> (Vec<String>, Option<String>) {
        match kind {
            Kind::Chat => (vec!["code".to_string()], Some(intent)),
            Kind::Code => {
                let mut spec = String::new();
                if !self.path.trim().is_empty() {
                    spec.push_str(self.path.trim());
                    spec.push(' ');
                }
                if self.quorum > 1 {
                    spec.push_str(&format!("x{} ", self.quorum));
                }
                spec.push_str(&intent);
                if !self.gate.trim().is_empty() {
                    spec.push_str(" -- ");
                    spec.push_str(self.gate.trim());
                }
                (vec!["code".to_string(), spec], None)
            }
            Kind::Cast => (vec!["cast".to_string(), intent], None),
            Kind::Conclave => (vec!["conclave".to_string(), intent], None),
            Kind::Scry => (vec!["scry".to_string(), intent], None),
            Kind::Roster => (vec!["roster".to_string()], None),
            Kind::Egregore => (vec!["egregore".to_string()], None),
            Kind::Models => (vec!["models".to_string()], None),
            Kind::AuthStatus => (vec!["auth".to_string()], None),
            Kind::AuthSet | Kind::AuthForget => (Vec::new(), None),
            Kind::Help => (vec!["help".to_string()], None),
            // Built directly by `submit_universe_cast` and
            // `submit_universe_host`, never through this free-intent form.
            Kind::Universe | Kind::Host => (Vec::new(), None),
        }
    }

    fn with_attachments(&self, intent: &str) -> String {
        if self.attachments.is_empty() {
            return intent.to_string();
        }
        let mut framed = String::from("Attached files for context:\n");
        for attachment in &self.attachments {
            framed.push_str(&format!(
                "\n===== {} =====\n{}\n",
                attachment.path.display(),
                attachment.text
            ));
        }
        framed.push_str("\n===== end of attachments =====\n\n");
        framed.push_str(intent);
        framed
    }

    pub(crate) fn add_attachment(&mut self, cwd: &Path) {
        let raw = self.attachment_path.trim();
        let path = if Path::new(raw).is_absolute() {
            PathBuf::from(raw)
        } else {
            cwd.join(raw)
        };
        if let Ok(metadata) = std::fs::metadata(&path) {
            if metadata.len() > MAX_ATTACHMENT_BYTES as u64 {
                self.notice = Some(format!(
                    "could not attach {}: {} byte per-file limit",
                    path.display(),
                    MAX_ATTACHMENT_BYTES
                ));
                return;
            }
        }
        let read = std::fs::File::open(&path).and_then(|file| {
            let mut text = String::new();
            file.take((MAX_ATTACHMENT_BYTES + 1) as u64)
                .read_to_string(&mut text)?;
            Ok(text)
        });
        match read {
            Ok(text) => {
                if let Err(message) = self.store_attachment(path.clone(), text) {
                    self.notice = Some(message);
                } else {
                    let bytes = self
                        .attachments
                        .iter()
                        .find(|attachment| attachment.path == path)
                        .map_or(0, |attachment| attachment.bytes);
                    self.attachment_path.clear();
                    self.notice = Some(format!("attached {} ({bytes} bytes)", path.display()));
                }
            }
            Err(error) => {
                self.notice = Some(format!("could not attach {}: {error}", path.display()));
            }
        }
    }

    pub(crate) fn attach_text(&mut self, label: impl Into<PathBuf>, text: String) {
        let path = label.into();
        if let Err(message) = self.store_attachment(path, text) {
            self.notice = Some(message);
        }
    }

    fn store_attachment(&mut self, path: PathBuf, text: String) -> Result<(), String> {
        let bytes = text.len();
        if bytes > MAX_ATTACHMENT_BYTES {
            return Err(format!(
                "could not attach {}: {} byte per-file limit",
                path.display(),
                MAX_ATTACHMENT_BYTES
            ));
        }
        let existing = self
            .attachments
            .iter()
            .find(|item| item.path == path)
            .map_or(0, |item| item.bytes);
        if existing == 0 && self.attachments.len() >= MAX_ATTACHMENTS {
            return Err(format!(
                "could not attach {}: {MAX_ATTACHMENTS} file limit",
                path.display()
            ));
        }
        let total = self
            .attachments
            .iter()
            .map(|item| item.bytes)
            .sum::<usize>()
            .saturating_sub(existing)
            .saturating_add(bytes);
        if total > MAX_ATTACHMENT_TOTAL_BYTES {
            return Err(format!(
                "could not attach {}: {} byte attachment budget",
                path.display(),
                MAX_ATTACHMENT_TOTAL_BYTES
            ));
        }
        self.attachments.retain(|item| item.path != path);
        self.attachments.push(Attachment { path, bytes, text });
        Ok(())
    }

    pub(crate) fn grant_selected(&mut self, access: ToolAccess, cwd: &Path) {
        let Some(task) = self.selected_task_mut() else {
            return;
        };
        if task.state != State::AwaitingPermission {
            return;
        }
        task.state = State::Queued;
        if let Some(value) = task
            .env
            .iter_mut()
            .find(|(key, _)| key == "KAOS_ALLOW_TOOLS")
            .map(|(_, value)| value)
        {
            *value = access.env().to_string();
        }
        self.tools = access;
        self.start_ready(cwd);
    }

    fn start_ready(&mut self, cwd: &Path) {
        let serial_busy = self
            .tasks
            .iter()
            .any(|task| task.lane == Lane::Serial && task.state == State::Running);
        let mut serial_claimed = serial_busy;
        let ids = self
            .tasks
            .iter()
            .filter(|task| task.state == State::Queued)
            .filter_map(|task| match task.lane {
                Lane::Parallel => Some(task.id),
                Lane::Serial if !serial_claimed => {
                    serial_claimed = true;
                    Some(task.id)
                }
                Lane::Serial => None,
            })
            .collect::<Vec<_>>();
        for id in ids {
            self.start(id, cwd);
        }
    }

    fn start(&mut self, id: u64, cwd: &Path) {
        let Some(index) = self.tasks.iter().position(|task| task.id == id) else {
            return;
        };
        if self.tasks[index].command.is_empty() {
            self.tasks[index].state = State::Cancelled;
            self.tasks[index].output.push("empty command".to_string());
            return;
        }
        // A launched child owns these values now. Keeping a second copy in the
        // completed task made chat history quadratic because stdin already
        // contains the preceding conversation.
        let (args, env, stdin) = {
            let task = &mut self.tasks[index];
            (
                std::mem::take(&mut task.command),
                std::mem::take(&mut task.env),
                task.stdin.take(),
            )
        };
        // A background task leaves this desk entirely: its own session, its
        // output in the registry log, and no pipe here for a closing window to
        // break. Nothing about it is watched from a job list, so it is started
        // before the job path below rather than inside it.
        if let Some(prompt) = self.tasks[index].stdin_path.clone() {
            let label = format!(
                "{} \u{00b7} {}",
                self.tasks[index].kind.label(),
                self.tasks[index]
                    .session
                    .as_deref()
                    .unwrap_or("(no session)")
            );
            let outcome = kaos_core::processes::spawn_detached_reading(
                &kaos_executable(),
                &args,
                cwd,
                &label,
                &env,
                Some(&prompt),
            );
            let task = &mut self.tasks[index];
            match outcome {
                Ok(record) => {
                    task.detached = Some(record.id.clone());
                    task.state = State::Running;
                    task.started_at = Some(Instant::now());
                    task.output.push(format!(
                        "started     {} \u{00b7} background \u{00b7} pid {} \u{00b7} {}",
                        task.kind.label(),
                        record.pid,
                        record.id
                    ));
                }
                Err(error) => {
                    task.state = State::Cancelled;
                    task.elapsed = Some(task.queued_at.elapsed());
                    task.output.push(error.clone());
                    self.notice = Some(error);
                }
            }
            return;
        }
        let program = kaos_executable();
        #[cfg(test)]
        let program = self.test_program.clone().unwrap_or(program);
        let launch = Launch {
            program,
            args,
            cwd: cwd.to_path_buf(),
            env,
            stdin,
            process_group: true,
        };
        match Job::spawn(id, launch) {
            Ok(job) => {
                self.jobs.push(job);
                let task = &mut self.tasks[index];
                task.state = State::Running;
                task.started_at = Some(Instant::now());
                task.output
                    .push(format!("started     {}", task.kind.label()));
            }
            Err(error) => {
                let task = &mut self.tasks[index];
                task.state = State::Cancelled;
                task.elapsed = Some(task.queued_at.elapsed());
                task.output.push(error.clone());
                self.notice = Some(error);
            }
        }
    }

    pub(crate) fn poll(&mut self, cwd: &Path) -> bool {
        let mut changed = self.drain_detached();
        let mut finished = Vec::new();
        for job in &self.jobs {
            for event in job.drain() {
                changed = true;
                match event {
                    Event::Line(line) => {
                        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == job.id) {
                            task.output.push(line);
                        }
                    }
                    Event::Done(code) => {
                        finished.push((job.id, code));
                        break;
                    }
                }
            }
        }
        for (id, code) in finished {
            self.jobs.retain(|job| job.id != id);
            if let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) {
                task.elapsed = Some(task.started_at.unwrap_or(task.queued_at).elapsed());
                task.state = if code == 0 {
                    State::Complete
                } else {
                    State::Cancelled
                };
                task.output.push(format!(
                    "{}     process exited {code}",
                    if code == 0 { "complete" } else { "cancelled" }
                ));
                // Anything still in the inbox was never taken, and it has to
                // go somewhere. Two ways that happens, and neither is a defect
                // to fix here: the turn ended before it reached another tool
                // boundary, or it ran on a subscription CLI whose own tool loop
                // Kaos does not drive and therefore has no boundary to offer.
                //
                // Reclaimed rather than left on disk, so the words become the
                // next turn instead of being silently dropped — which is the
                // one outcome this channel must not have, the sender having
                // already watched their message be accepted.
                if let (Some(path), Some(session)) = (task.inbox.take(), task.session.clone()) {
                    let unread = kaos_core::inbox::drain(&path);
                    let _ = std::fs::remove_file(&path);
                    if !unread.is_empty() {
                        self.unread.push((session, unread));
                    }
                }
            }
        }
        if changed {
            self.start_ready(cwd);
        }
        changed |= self.poll_progress(Instant::now());
        changed
    }

    fn poll_progress(&mut self, now: Instant) -> bool {
        self.poll_progress_at(
            now,
            crate::progress::interval(),
            kaos_core::config::enabled("KAOS_PROGRESS_MODEL"),
        )
    }

    fn poll_progress_at(&mut self, now: Instant, every: Option<Duration>, summarize: bool) -> bool {
        let Some(every) = every else {
            self.progress.clear();
            return false;
        };
        self.progress.retain(|id, _| {
            self.tasks
                .iter()
                .any(|task| task.id == *id && task.state == State::Running)
        });
        let mut changed = false;
        for task in self.tasks.iter_mut().filter(|task| {
            task.kind == Kind::Chat && task.session.is_some() && task.state == State::Running
        }) {
            let model = task
                .env
                .iter()
                .find(|(key, _)| key == "KAOS_MODEL")
                .map(|(_, value)| value.clone())
                .unwrap_or_else(kaos_agent::provider::global_model);
            let progress = self
                .progress
                .entry(task.id)
                .or_insert_with(|| crate::progress::Progress::new(now));
            if let Some(message) = progress.poll(
                now,
                every,
                summarize,
                task.elapsed(),
                &model,
                task.stdin.as_deref().unwrap_or(&task.label),
                task.output.as_slice(),
            ) {
                task.output.push(message);
                changed = true;
            }
        }
        changed
    }

    /// Fold each background task's new output into its row, and settle it when
    /// its process ends.
    ///
    /// The detached counterpart of the job loop above. A background task holds
    /// no pipe here — that is the whole point of it, since a pipe is what dies
    /// with a closing window — so the registry log is the same output by
    /// another route, read from wherever this desk last stopped.
    ///
    /// Settling has to happen here too, because nothing else will: a detached
    /// task has no job whose exit `poll` could notice.
    fn drain_detached(&mut self) -> bool {
        use std::io::{Read, Seek, SeekFrom};
        let mut changed = false;
        let mut settled = Vec::new();
        for task in self.tasks.iter_mut() {
            let Some(process) = task.detached.clone() else {
                continue;
            };
            let path = kaos_core::processes::log_path(&process);
            if let Ok(mut file) = std::fs::File::open(&path) {
                if file.seek(SeekFrom::Start(task.log_read)).is_ok() {
                    let mut fresh = String::new();
                    if file.read_to_string(&mut fresh).is_ok() && !fresh.is_empty() {
                        task.log_read += fresh.len() as u64;
                        for line in fresh.lines() {
                            // Stripped here, at the one place a detached
                            // child's output enters, exactly as `process::Job`
                            // does for the piped path: the child writes for a
                            // terminal and nothing in this editor renders an
                            // escape sequence.
                            task.output
                                .push(kaos_core::chat::strip_terminal_escapes(line));
                        }
                        changed = true;
                    }
                }
            }
            if task.state.terminal() {
                continue;
            }
            // The registry owns the answer, and can also stop knowing it: a
            // record that was reaped or forgotten is gone, and a row claiming
            // otherwise would wait for a process nobody can observe. Either way
            // the turn is over as far as this desk is concerned, and its output
            // is already folded in above.
            let alive = kaos_core::processes::get(&process).is_some_and(|record| record.alive());
            if !alive {
                settled.push(task.id);
            }
        }
        for id in settled {
            if let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) {
                task.elapsed = Some(task.started_at.unwrap_or(task.queued_at).elapsed());
                task.state = State::Complete;
                task.output
                    .push("complete    background process ended".to_string());
                changed = true;
            }
        }
        changed
    }

    /// Messages handed to a turn that ended without taking them.
    ///
    /// Answers them once, so the caller can send them as the next turn; a
    /// second call is empty.
    pub(crate) fn take_unread(&mut self) -> Vec<(String, Vec<String>)> {
        std::mem::take(&mut self.unread)
    }

    pub(crate) fn cancel_selected(&mut self, cwd: &Path) {
        let Some(id) = self.selected else {
            return;
        };
        if let Some(job) = self.jobs.iter().find(|job| job.id == id) {
            job.kill();
        }
        self.jobs.retain(|job| job.id != id);
        // A background task holds no job here — that is the whole point of it —
        // so the kill above reached nothing. It is still stoppable: the registry
        // knows its pid, and "stop" means the process, not the row. Skipping
        // this is how one chat came to have two live children: stop retired the
        // row, the next message found the session idle and spawned a second
        // child, and the first went on working and streaming into a log nobody
        // was reading — invisible in this desk, billed on the provider.
        let detached = self
            .tasks
            .iter()
            .find(|task| task.id == id)
            .and_then(|task| task.detached.clone())
            .filter(|process| {
                kaos_core::processes::get(process).is_some_and(|record| record.alive())
            });
        if let Some(process) = detached {
            if let Err(error) = kaos_core::processes::stop(&process) {
                if let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) {
                    task.output
                        .push(format!("could not stop {process}: {error}"));
                }
                return;
            }
        }
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) {
            if !task.state.terminal() {
                task.state = State::Cancelled;
                task.elapsed = Some(task.queued_at.elapsed());
                task.output.push("cancelled   by user".to_string());
            }
        }
        self.start_ready(cwd);
    }

    /// Stop the active chat turn for one session without disturbing unrelated
    /// actions or conversations.
    pub(crate) fn cancel_session(&mut self, session: &str, cwd: &Path) -> bool {
        let Some(id) = self
            .tasks
            .iter()
            .find(|task| task.session.as_deref() == Some(session) && !task.state.terminal())
            .map(|task| task.id)
        else {
            return false;
        };
        self.selected = Some(id);
        self.cancel_selected(cwd);
        true
    }

    /// Stop every active model/tool action owned by this desk.
    pub(crate) fn cancel_all(&mut self, cwd: &Path) {
        let active = self
            .tasks
            .iter()
            .filter(|task| !task.state.terminal())
            .map(|task| task.id)
            .collect::<Vec<_>>();
        for id in active {
            self.selected = Some(id);
            self.cancel_selected(cwd);
        }
    }

    pub(crate) fn remove_selected(&mut self) {
        let Some(id) = self.selected else {
            return;
        };
        let Some(index) = self.tasks.iter().position(|task| task.id == id) else {
            return;
        };
        if self.tasks[index].state == State::Running {
            self.notice = Some("cancel a running task before removing it".to_string());
            return;
        }
        self.tasks.remove(index);
        self.selected = self
            .tasks
            .get(index.min(self.tasks.len().saturating_sub(1)))
            .map(|task| task.id);
    }

    pub(crate) fn selected_task(&self) -> Option<&Task> {
        let id = self.selected?;
        self.tasks.iter().find(|task| task.id == id)
    }

    fn selected_task_mut(&mut self) -> Option<&mut Task> {
        let id = self.selected?;
        self.tasks.iter_mut().find(|task| task.id == id)
    }

    pub(crate) fn active_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|task| !task.state.terminal())
            .count()
    }

    /// Say something to a conversation's turn that is already running.
    ///
    /// Answers whether it was taken. `false` when the turn has already landed
    /// or was never started, which is the caller's cue to send it as an
    /// ordinary next turn instead — the message must go SOMEWHERE, and a
    /// silently dropped one is the worst outcome available.
    ///
    /// The child takes it at its next tool boundary; see [`kaos_core::inbox`].
    /// It is therefore not instant, and deliberately so: it arrives when the
    /// agent can act on it without abandoning work in flight.
    pub(crate) fn say_to_session(&self, session: &str, message: &str) -> bool {
        let Some(task) = self.session_task(session) else {
            return false;
        };
        // A queued task has no child yet. Its inbox would be drained by the
        // child on its first boundary, which is after the turn has begun — so
        // the message would arrive, but out of order with the intent it is
        // amending. Better as its own turn.
        if task.state != State::Running {
            return false;
        }
        let Some(path) = &task.inbox else {
            return false;
        };
        kaos_core::inbox::send(path, message).is_ok()
    }

    pub(crate) fn session_active(&self, session: &str) -> bool {
        self.session_task(session).is_some()
    }

    pub(crate) fn session_can_steer(&self, session: &str) -> bool {
        self.session_task(session)
            .is_some_and(|task| task.state == State::Running && task.inbox.is_some())
    }

    fn session_task(&self, session: &str) -> Option<&Task> {
        self.tasks
            .iter()
            .find(|task| task.session.as_deref() == Some(session) && !task.state.terminal())
    }

    /// What the model has produced so far for this session's turn in flight.
    ///
    /// A chat turn is a child process streaming into a retained log, so the
    /// answer exists long before it is finished. Showing only the delivered
    /// reply meant watching a still window for however long the work took.
    pub(crate) fn session_stream(&self, session: &str) -> Option<(Vec<String>, String)> {
        let task = self.session_task(session)?;
        let lines = task
            .output
            .iter()
            .filter(|line| !line.starts_with("started") && !line.starts_with("complete"))
            .cloned()
            .collect();
        Some((lines, task.timer()))
    }

    /// The raw lines a session's turn in flight has produced, markers and all.
    ///
    /// [`Desk::session_stream`] is the same output cleaned up for display and
    /// copied out; this is for a reader that counts rather than shows — it
    /// borrows, and it keeps the fold markers, because what a line IS decides
    /// whether it is counted.
    pub(crate) fn session_output(&self, session: &str) -> Option<&[String]> {
        self.session_task(session)
            .map(|task| task.output.as_slice())
    }

    /// Completed chat replies not yet transferred into their durable sessions.
    pub(crate) fn take_chat_replies(&mut self) -> Vec<(String, String, String)> {
        let mut replies = Vec::new();
        for task in &mut self.tasks {
            let Some(session) = task.session.clone() else {
                continue;
            };
            if task.delivered || !task.state.terminal() {
                continue;
            }
            task.delivered = true;
            let stopped = task.state != State::Complete;
            let text = task
                .output
                .iter()
                .filter(|line| {
                    !line.starts_with("started")
                        && !line.starts_with("complete")
                        && !line.starts_with("cancelled")
                })
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let trace = kaos_core::chat::extract_chat_trace(&text);
            let text = kaos_core::chat::extract_chat_reply(&text);
            task.output.clear();
            // A stopped turn is delivered too. Interrupting a model is a way of
            // steering it, not of undoing it: dropping the turn left the reader
            // with their own question and no reply beneath it, and threw away
            // however long the model had already worked. What it managed is
            // kept, marked as stopped so it reads as what it is.
            let body = match (stopped, text.trim().is_empty()) {
                (true, true) => format!("{STOPPED_MARK} before the model answered"),
                (true, false) => format!("{text}\n\n{STOPPED_MARK} mid-answer"),
                (false, true) => EMPTY_TURN_NOTICE.to_string(),
                (false, false) => text,
            };
            task.output.push(if stopped {
                "reply       partial turn delivered · stopped".to_string()
            } else {
                "reply       delivered to durable session".to_string()
            });
            replies.push((session, body, trace));
        }
        replies
    }

    fn prune_history(&mut self) {
        while self.tasks.len() >= MAX_TASK_HISTORY {
            let Some(index) = self.tasks.iter().position(|task| {
                task.state.terminal() && (task.session.is_none() || task.delivered)
            }) else {
                break;
            };
            self.tasks.remove(index);
        }
    }
}

/// The explicit runtime inherited by every headless being in a multiverse.
///
/// Claude keeps its ordinary shell tools in both states and the live guard
/// decides whether an elevation word is permitted. Codex cannot express that
/// split: its command-capable mode is also unsandboxed, so it follows the sudo
/// checkbox exactly. The scope makes both choices live again inside a host
/// that may have been running since before the checkbox changed.
fn multiverse_agent_env(scope: &Path) -> Vec<(String, String)> {
    let full_machine_access = kaos_agent::inference::full_machine_access();
    multiverse_agent_env_for(
        scope,
        full_machine_access || kaos_agent::inference::multiverse_sudo_allowed(),
        full_machine_access,
    )
}

fn multiverse_agent_env_for(
    scope: &Path,
    allow_sudo: bool,
    full_machine_access: bool,
) -> Vec<(String, String)> {
    vec![
        (
            kaos_universe::root::ENV.into(),
            kaos_universe::root::Root::for_registry(scope).key(),
        ),
        (
            kaos_core::authority::ENV.into(),
            kaos_core::authority::Authority::Commands.export().into(),
        ),
        (
            kaos_core::authority::LEGACY_ENV.into(),
            kaos_core::authority::Authority::Commands.legacy().into(),
        ),
        (
            "KAOS_ALLOW_SUDO".into(),
            if allow_sudo { "1" } else { "0" }.into(),
        ),
        (
            "KAOS_FULL_MACHINE_ACCESS".into(),
            if full_machine_access { "1" } else { "0" }.into(),
        ),
        (
            "KAOS_LOAD_ANYWHERE".into(),
            if full_machine_access { "1" } else { "0" }.into(),
        ),
        (
            kaos_agent::inference::SCOPE_ENV.into(),
            scope.display().to_string(),
        ),
    ]
}

/// The fixed environment one chat turn's child process is launched with,
/// before `enqueue`'s own additions (`KAOS_MODEL`'s global fallback,
/// `KAOS_THINK`, `KAOS_ALLOW_TOOLS`, `KAOS_FOLD`).
///
/// A free function rather than inline in [`Desk::submit_chat`] so it is
/// testable without spawning the child that function immediately launches —
/// `submit_chat` calls `enqueue` with `needs_permission: false`, which starts
/// the process right away and drains `env` into the spawn attempt before a
/// test could read it back.
fn chat_env(
    session: &str,
    resume: bool,
    model: Option<&str>,
    knowledge: bool,
    auto: bool,
    authority: kaos_core::authority::Authority,
) -> Vec<(String, String)> {
    let mut env = vec![
        // Stated even when off, for the same reason the knowledge toggle below
        // is: this editor may itself have been launched under `KAOS_AUTO=1`, and
        // a supervised conversation that merely inherited that would heal turns
        // the reader expected to see fail.
        (
            kaos_core::auto::ENABLE_ENV.to_string(),
            kaos_core::auto::export(auto).to_string(),
        ),
        // What this conversation was granted, stated explicitly and per turn.
        // The legacy boolean travels beside it for the parts of the tree that
        // still read that one, so nothing has to be converted at once.
        (
            kaos_core::authority::ENV.to_string(),
            authority.export().to_string(),
        ),
        (
            kaos_core::authority::LEGACY_ENV.to_string(),
            authority.legacy().to_string(),
        ),
        ("KAOS_RAW_CHAT_TASK_STDIN".to_string(), "1".to_string()),
        ("KAOS_CHAT_OUTPUT".to_string(), "1".to_string()),
        ("KAOS_CHAT_TRACE".to_string(), "1".to_string()),
        ("KAOS_SESSION".to_string(), session.to_string()),
        (
            "KAOS_RESUME".to_string(),
            if resume { "1" } else { "0" }.to_string(),
        ),
        // This conversation's own choice, always stated explicitly — unlike
        // the model below, which falls through to the global default when
        // the session names none. A checkbox has no equivalent "unset": off
        // is a real, deliberate value here, not an absence, so it is pushed
        // as `0` exactly as readily as `1` is. Without this, a global
        // `KAOS_REBIS_KNOWLEDGE = 1` (set through `/config` or the Settings
        // tab, for the terminal's own chats) would leak into every visual
        // conversation whose own checkbox was left off, rather than the
        // checkbox being that conversation's whole say in the matter.
        (
            "KAOS_REBIS_KNOWLEDGE".to_string(),
            if knowledge { "1" } else { "0" }.to_string(),
        ),
    ];
    // The conversation's own model, when it names one.
    //
    // Without this the picker in the chat row would be decoration: the
    // session recorded a choice, the child read the global `KAOS_MODEL`,
    // and the two disagreed silently. Passed per turn rather than written
    // to the config, because it is this conversation's choice and must not
    // reach into every other surface that reads that setting.
    if let Some(model) = model.filter(|model| !model.trim().is_empty()) {
        env.push(("KAOS_MODEL".to_string(), model.to_string()));
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_progress_is_per_turn_and_stops_on_cancel_completion_or_disable() {
        let mut desk = Desk::default();
        let first = desk.test_streaming("progress-first");
        let second = desk.test_streaming("progress-second");
        desk.test_line(first, "step      reading the first project");
        desk.test_line(second, "step      checking the second project");
        let now = Instant::now();
        let every = Duration::from_secs(15);
        assert!(desk.poll_progress_at(now, Some(every), false));
        let first_output = desk.session_output("progress-first").unwrap().join("\n");
        assert!(first_output.contains("reading the first project"));
        assert!(!first_output.contains("second project"));
        desk.cancel_session("progress-first", Path::new("."));
        let stopped_len = desk
            .tasks
            .iter()
            .find(|t| t.id == first)
            .unwrap()
            .output
            .len();
        assert!(
            desk.poll_progress_at(now + every, Some(every), false),
            "active silent work still gets a heartbeat"
        );
        desk.test_line(second, "step      verifying the second project");
        assert!(
            !desk.poll_progress_at(now + every, Some(every), false),
            "updates remain bounded by the interval"
        );
        assert_eq!(
            desk.tasks
                .iter()
                .find(|t| t.id == first)
                .unwrap()
                .output
                .len(),
            stopped_len
        );
        assert_eq!(desk.progress.len(), 1);
        desk.test_line(second, "chat    final answer");
        desk.test_line(second, "The second project is checked.");
        desk.tasks
            .iter_mut()
            .find(|t| t.id == second)
            .unwrap()
            .state = State::Complete;
        assert!(!desk.poll_progress_at(now + every * 2, Some(every), false));
        assert!(desk.progress.is_empty());
        let replies = desk.take_chat_replies();
        let (_, reply, trace) = replies
            .iter()
            .find(|(session, _, _)| session == "progress-second")
            .unwrap();
        assert_eq!(reply, "The second project is checked.");
        assert!(trace.contains("Progress ·"));
        desk.test_streaming("progress-disabled");
        assert!(!desk.poll_progress_at(now, None, false));
        assert!(desk.progress.is_empty());
        assert!(desk.session_output("progress-disabled").unwrap().is_empty());
    }

    #[test]
    fn every_headless_multiverse_agent_receives_the_global_authority_choices() {
        let scope = Path::new("/tmp/kaos-test-multiverse");
        for (sudo, full) in [(false, false), (true, false), (true, true)] {
            let env = multiverse_agent_env_for(scope, sudo, full);
            let value = |key: &str| {
                env.iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.as_str())
            };
            let sudo = if sudo { "1" } else { "0" };
            let full = if full { "1" } else { "0" };
            assert_eq!(value("KAOS_ALLOW_SUDO"), Some(sudo));
            assert_eq!(value("KAOS_FULL_MACHINE_ACCESS"), Some(full));
            assert_eq!(value("KAOS_LOAD_ANYWHERE"), Some(full));
            assert_eq!(value(kaos_universe::root::ENV), Some("home"));
            assert_eq!(
                value(kaos_core::authority::ENV),
                Some(kaos_core::authority::Authority::Commands.export())
            );
            assert_eq!(
                value(kaos_agent::inference::SCOPE_ENV),
                Some(scope.to_str().unwrap())
            );
        }
        let env = multiverse_agent_env_for(
            Path::new("/tmp/project/.pleroma/state/god/.universe/work"),
            false,
            false,
        );
        assert!(env
            .iter()
            .any(|(key, value)| key == kaos_universe::root::ENV && value == "/tmp/project"));
    }

    /// A background chat turn is picked up by a window that did not start it.
    ///
    /// This is what makes a background turn resumable rather than merely
    /// surviving: the process kept working and kept writing to the registry
    /// log, and a window arriving afterwards reads the WHOLE stream rather than
    /// the tail that happened to land after somebody got back. Before this, a
    /// window closed mid-turn took the turn and the only copy of its stream, so
    /// reopening showed the question with nothing underneath it.
    #[test]
    fn a_background_chat_turn_is_reattached_and_its_whole_stream_replayed() {
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-visual-actions-registry-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        // A turn that ran in the background and has already finished: no live
        // pid, and a log holding everything it said.
        let process = "chat-bg-fixture";
        let record = kaos_core::processes::Record {
            id: process.to_string(),
            pid: 1,
            label: "chat".to_string(),
            cwd: std::path::PathBuf::from("."),
            started: 0,
            argv: Vec::new(),
        };
        kaos_core::processes::save(&record).expect("record");
        std::fs::write(
            kaos_core::processes::log_path(process),
            "chat    thinking\nchat    \u{1b}[31mand answering\u{1b}[0m\n",
        )
        .expect("log");

        let mut desk = Desk::default();
        let id = desk
            .adopt_chat("session-a", process)
            .expect("the record is in the registry");
        assert_eq!(
            desk.adopt_chat("session-a", process),
            Some(id),
            "adopting the same turn twice is one task, not two"
        );

        assert!(desk.poll(Path::new(".")), "the log had something to say");
        let task = desk.tasks.iter().find(|task| task.id == id).expect("task");
        assert!(
            task.output.iter().any(|line| line == "chat    thinking"),
            "the stream is read from the START, not from wherever this desk              happened to open it: {:?}",
            task.output.as_slice()
        );
        assert!(
            task.output
                .iter()
                .any(|line| line == "chat    and answering"),
            "and a detached child's colour codes are stripped on the way in,              exactly as a piped one's are: {:?}",
            task.output.as_slice()
        );
        assert_eq!(
            task.state,
            State::Complete,
            "its process is gone, so the turn is settled — nothing else would"
        );

        // And it is delivered to the transcript like any other turn, so a
        // reopened conversation gets the answer rather than only the trace.
        let replies = desk.take_chat_replies();
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!(replies[0].0, "session-a");

        // An unknown record is not an error and not a row: there is simply
        // nothing left out there to attach to.
        assert_eq!(desk.adopt_chat("session-a", "no-such-record"), None);

        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// Stopping a background turn stops the PROCESS, not only the row.
    ///
    /// Reported from use: send a message with `background` ticked, press stop,
    /// send another — and the conversation began answering twice. The stop had
    /// retired the row and left the detached child alive in the registry: no
    /// job existed for it here, so the kill reached nothing, and the next
    /// message found the session idle and spawned a second child while the
    /// first went on working and streaming into a log nobody was reading.
    /// Two minds answering one conversation, one of them invisible and both
    /// billed.
    #[test]
    fn stopping_a_background_turn_stops_its_process() {
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-actions-stop-bg-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        // A real background turn, really running. The defect is about a live
        // process the desk holds no pipe to, so the fixture is a live process
        // the desk holds no pipe to — not a flag in a file.
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();
        let record = kaos_core::processes::Record {
            id: "chat-stop-fixture".to_string(),
            pid,
            label: "chat".to_string(),
            cwd: std::path::PathBuf::from("."),
            started: kaos_core::processes::now_secs(),
            argv: vec!["kaos".into(), "code".into()],
        };
        kaos_core::processes::save(&record).expect("record");

        let mut desk = Desk::default();
        let id = desk
            .adopt_chat("session-a", "chat-stop-fixture")
            .expect("the record is in the registry");
        desk.selected = Some(id);
        desk.cancel_selected(std::path::Path::new("."));

        let task = desk.tasks.iter().find(|task| task.id == id).expect("task");
        assert_eq!(
            task.state,
            State::Cancelled,
            "the row is retired, as it always was"
        );
        for _ in 0..40 {
            if !kaos_core::processes::pid_alive(pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            !kaos_core::processes::pid_alive(pid),
            "and the PROCESS is stopped — the row alone was the bug: the next \
             message would otherwise have found the session idle and spawned a \
             second child while this one kept working"
        );

        let _ = child.wait();
        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// Two conversations at once, which is what a second chat tab is for.
    ///
    /// They both stayed in the serial lane, so the second sat Queued behind the
    /// first until it finished. The lane came from the Actions tab's radio —
    /// form state on a tab that excludes `Kind::Chat` from its own picker, so a
    /// chat could not set it and inherited it regardless.
    #[test]
    fn two_conversations_run_at_the_same_time() {
        let cwd = std::env::temp_dir();
        let mut desk = Desk::default();
        // The radio at its default, which is the state a person who has never
        // opened the Actions tab is in.
        assert_eq!(desk.lane, Lane::Serial);
        let first = desk.submit_chat(
            "first".to_string(),
            "session-a".to_string(),
            false,
            &cwd,
            None,
            false,
            false,
            kaos_core::authority::Authority::default(),
            false,
        );
        let second = desk.submit_chat(
            "second".to_string(),
            "session-b".to_string(),
            false,
            &cwd,
            None,
            false,
            false,
            kaos_core::authority::Authority::default(),
            false,
        );
        for id in [first, second] {
            let task = desk
                .tasks
                .iter()
                .find(|task| task.id == id)
                .expect("the chat was enqueued");
            assert_eq!(
                task.lane,
                Lane::Parallel,
                "a conversation took the contended lane"
            );
            assert_ne!(
                task.state,
                State::Queued,
                "chat #{id} is waiting its turn behind another conversation"
            );
        }
        // And each keeps its own inbox, so a message typed at one cannot reach
        // the other.
        let inboxes = desk
            .tasks
            .iter()
            .filter_map(|task| task.inbox.clone())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(inboxes.len(), 2, "the two conversations share an inbox");
    }

    /// Everything else still honours the radio: the serial lane exists because
    /// two coding agents in one checkout contend, and that has not changed.
    #[test]
    fn the_serial_lane_still_holds_for_work_that_contends() {
        let cwd = std::env::temp_dir();
        let mut desk = Desk::default();
        desk.lane = Lane::Serial;
        let first = desk.enqueue(
            Kind::Code,
            vec!["code".to_string(), "one".to_string()],
            None,
            Vec::new(),
            None,
            false,
            &cwd,
            false,
        );
        let second = desk.enqueue(
            Kind::Code,
            vec!["code".to_string(), "two".to_string()],
            None,
            Vec::new(),
            None,
            false,
            &cwd,
            false,
        );
        let lane_of = |id: u64| {
            desk.tasks
                .iter()
                .find(|task| task.id == id)
                .expect("enqueued")
                .lane
        };
        assert_eq!(lane_of(first), Lane::Serial);
        assert_eq!(lane_of(second), Lane::Serial);
    }

    /// Abraxas casts are detached and launched immediately. Their history row
    /// must not inherit the Actions form's serial lane and suggest that the
    /// multiverse sequencer queued them.
    #[test]
    fn an_abraxas_cast_does_not_claim_the_serial_queue() {
        let cwd = std::env::temp_dir();
        let mut desk = Desk::default();
        desk.test_program = Some(PathBuf::from("/bin/true"));
        assert_eq!(desk.lane, Lane::Serial);
        let id = desk.enqueue(
            Kind::Universe,
            vec!["universe".to_string()],
            None,
            Vec::new(),
            None,
            false,
            &cwd,
            false,
        );
        let task = desk
            .tasks
            .iter()
            .find(|task| task.id == id)
            .expect("the cast is retained");
        assert_eq!(task.lane, Lane::Parallel);
        assert_ne!(task.state, State::Queued);
    }

    /// One chat task in a given state, with or without an inbox.
    fn chat_task(state: State, inbox: Option<PathBuf>) -> Desk {
        let mut desk = Desk::default();
        desk.tasks.push(Task {
            id: 1,
            kind: Kind::Chat,
            label: "chat".to_string(),
            state,
            lane: Lane::Serial,
            output: RetainedLog::default(),
            queued_at: Instant::now(),
            started_at: Some(Instant::now()),
            elapsed: None,
            command: vec!["code".to_string()],
            stdin: None,
            env: Vec::new(),
            session: Some("s1".to_string()),
            delivered: false,
            inbox,
            detached: None,
            log_read: 0,
            stdin_path: None,
        });
        // The row above claimed id 1, so the counter has to move past it or the
        // next task submitted is given the same id and every lookup by id finds
        // the fixture instead.
        desk.next_id = 2;
        desk
    }

    fn scratch_inbox(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "kaos-visual-inbox-test-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("taking"));
        path
    }

    /// A conversation that has been enqueued and not started, so its env is
    /// still on the task rather than moved into a live child.
    ///
    /// It is held by PERMISSION. It used to be held by lane contention — a
    /// running chat kept the serial lane and this one queued behind it — which
    /// worked and was a fixture built on a bug: two conversations at once is
    /// the thing a second chat tab is for, and it did not work. Chats take the
    /// parallel lane now, so nothing holds one, and the fixture says how it is
    /// holding this one instead of relying on a side effect.
    ///
    /// The two calls below are `submit_chat`'s own body with
    /// `needs_permission` flipped, so what is measured is still `chat_env`'s
    /// bindings under `enqueue`'s defaulting layer.
    fn queued_chat(model: Option<String>, session: &str) -> (Desk, u64) {
        let mut desk = Desk::default();
        // No Rebis reference, not on full auto: this is testing which model
        // binding reaches the child, and all three would only add noise.
        let env = chat_env(
            session,
            false,
            model.as_deref(),
            false,
            false,
            kaos_core::authority::Authority::Answer,
        );
        let id = desk.enqueue(
            Kind::Chat,
            vec!["code".to_string()],
            Some("hello".to_string()),
            env,
            Some(session.to_string()),
            true,
            Path::new("."),
            false,
        );
        assert_eq!(
            desk.tasks
                .iter()
                .find(|task| task.id == id)
                .map(|task| task.state),
            Some(State::AwaitingPermission),
            "the fixture only works while the task has not started"
        );
        (desk, id)
    }

    #[test]
    fn a_conversations_own_model_survives_the_configured_default() {
        let (desk, id) = queued_chat(Some("ollama:qwen3:14b".to_string()), "s1");
        let task = desk.tasks.iter().find(|task| task.id == id).expect("task");
        // Exactly one binding reaches the child. Two would be worse than the
        // wrong one: `Command::envs` silently takes the last, so the bug was
        // invisible in the env list and only showed up as a conversation
        // answering on the wrong mind.
        let bindings: Vec<&str> = task
            .env
            .iter()
            .filter(|(key, _)| key == "KAOS_MODEL")
            .map(|(_, value)| value.as_str())
            .collect();
        assert_eq!(
            bindings,
            vec!["ollama:qwen3:14b"],
            "the picker's choice, and only it"
        );
    }

    #[test]
    fn a_conversation_that_names_no_model_still_gets_the_configured_one() {
        // Blank, as a session opened before the picker existed would be.
        let (desk, id) = queued_chat(Some("   ".to_string()), "s2");
        let task = desk.tasks.iter().find(|task| task.id == id).expect("task");
        assert_eq!(
            task.env
                .iter()
                .filter(|(key, _)| key == "KAOS_MODEL")
                .count(),
            1,
            "the default still arrives when nothing was stated"
        );
    }

    #[test]
    fn a_running_conversation_takes_what_is_said_to_it() {
        let path = scratch_inbox("running");
        let desk = chat_task(State::Running, Some(path.clone()));
        assert!(desk.say_to_session("s1", "check the other file"));
        assert_eq!(
            kaos_core::inbox::drain(&path),
            vec!["check the other file"],
            "it is left where the child looks for it"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn queued_chat_waits_until_explicit_steering_and_keeps_failed_sends() {
        crate::tests::scratch_session_store();
        let path = scratch_inbox("explicit-steer");
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        editor.actions = chat_task(State::Running, Some(path.clone()));
        let mut chat = crate::ChatPane::default();
        chat.session.id = "s1".into();
        chat.browsing = false;
        chat.queued = vec!["wait for later".into(), "change course now".into()];
        editor.tabs.open("chat", crate::Pane::Chat(chat));
        editor.dispatch_queued_chat();
        assert!(kaos_core::inbox::drain(&path).is_empty());
        assert_eq!(editor.chat_pane_mut("s1").unwrap().queued.len(), 2);
        editor.steer_queued_chat("s1", 1).unwrap();
        assert_eq!(kaos_core::inbox::drain(&path), ["change course now"]);
        let chat = editor.chat_pane_mut("s1").unwrap();
        assert_eq!(chat.queued, ["wait for later"]);
        assert_eq!(chat.session.turns.last().unwrap().text, "change course now");
        editor.actions.tasks[0].state = State::Complete;
        assert!(editor.steer_queued_chat("s1", 0).is_err());
        assert_eq!(
            editor.chat_pane_mut("s1").unwrap().queued,
            ["wait for later"]
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_conversation_that_has_not_started_refuses_and_says_so() {
        let path = scratch_inbox("queued");
        let desk = chat_task(State::Queued, Some(path.clone()));
        // A queued task has no child yet. Its inbox WOULD be drained on the
        // first boundary — after the turn began — so the message would arrive
        // out of order with the intent it is amending. Refusing sends it as its
        // own turn instead, which is the honest ordering.
        assert!(!desk.say_to_session("s1", "one more thing"));
        assert!(kaos_core::inbox::drain(&path).is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn there_is_nothing_to_say_to_a_turn_that_has_landed() {
        let path = scratch_inbox("done");
        let desk = chat_task(State::Complete, Some(path.clone()));
        assert!(!desk.say_to_session("s1", "wait"));
        assert!(!desk.say_to_session("other-session", "wait"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn kind_metadata_covers_every_action() {
        for kind in Kind::ALL {
            assert!(!kind.label().is_empty());
        }
    }

    /// `enqueue` drains a started task's `env` into the spawn attempt
    /// (`std::mem::take`), so inspecting it after a real `submit_chat` only
    /// sees what is left AFTER launch — nothing, once started. Calling
    /// `enqueue` directly with `needs_permission: true` skips the launch
    /// (`AwaitingPermission` rather than `start_ready`) and leaves `env`
    /// sitting on the task exactly as built, which is what these tests need
    /// to inspect: the bug was in how that vector was built, not in how it
    /// was spawned.
    #[test]
    fn the_auto_stance_is_always_stated_explicitly_too() {
        // Same law as the knowledge checkbox below, and for the same reason: a
        // desk launched under `KAOS_AUTO=1` must not heal a conversation whose
        // own checkbox said no.
        for (auto, expected) in [(true, "1"), (false, "0")] {
            let env = chat_env(
                "s1",
                false,
                None,
                false,
                auto,
                kaos_core::authority::Authority::Answer,
            );
            assert_eq!(
                env.iter()
                    .find(|(key, _)| key == kaos_core::auto::ENABLE_ENV)
                    .map(|(_, value)| value.as_str()),
                Some(expected)
            );
        }
    }

    /// Two conversations at two levels is an ordinary pair to have open, so the
    /// level travels with the turn rather than being read from the process.
    #[test]
    fn the_granted_level_reaches_the_child_and_the_legacy_flag_agrees() {
        for level in kaos_core::authority::Authority::ALL {
            let env = chat_env("s1", false, None, false, false, *level);
            let value = |key: &str| {
                env.iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.as_str())
            };
            assert_eq!(value(kaos_core::authority::ENV), Some(level.export()));
            assert_eq!(
                value(kaos_core::authority::LEGACY_ENV),
                Some(level.legacy())
            );
        }
    }

    #[test]
    fn the_knowledge_checkbox_is_always_stated_explicitly() {
        let on = chat_env(
            "s1",
            false,
            None,
            true,
            false,
            kaos_core::authority::Authority::Answer,
        );
        assert_eq!(
            on.iter()
                .find(|(key, _)| key == "KAOS_REBIS_KNOWLEDGE")
                .map(|(_, value)| value.as_str()),
            Some("1")
        );

        let off = chat_env(
            "s1",
            false,
            None,
            false,
            false,
            kaos_core::authority::Authority::Answer,
        );
        assert_eq!(
            off.iter()
                .find(|(key, _)| key == "KAOS_REBIS_KNOWLEDGE")
                .map(|(_, value)| value.as_str()),
            Some("0"),
            "off is a real value here, not an absence — a global default \
             must not leak into a conversation whose own checkbox said no"
        );
    }

    #[test]
    fn a_chats_own_model_choice_survives_enqueue() {
        // `enqueue` used to push the global KAOS_MODEL unconditionally, after
        // `submit_chat` had already pushed the conversation's own choice —
        // and since `env` is a `Vec` applied via `Command::envs`, the later
        // entry always won. The picker recorded a choice; the child ran on
        // the global setting anyway.
        let mut desk = Desk::default();
        desk.enqueue(
            Kind::Chat,
            vec!["code".to_string()],
            Some("hello".to_string()),
            vec![("KAOS_MODEL".to_string(), "ollama:qwen3:4b".to_string())],
            Some("s1".to_string()),
            true,
            Path::new("."),
            false,
        );
        let task = desk.tasks.last().expect("chat task enqueued");
        let models: Vec<&str> = task
            .env
            .iter()
            .filter(|(key, _)| key == "KAOS_MODEL")
            .map(|(_, value)| value.as_str())
            .collect();
        assert_eq!(
            models,
            vec!["ollama:qwen3:4b"],
            "exactly one KAOS_MODEL entry, and it is the conversation's own choice"
        );
    }

    #[test]
    fn a_chat_with_no_model_choice_falls_back_to_the_global_default() {
        let mut desk = Desk::default();
        desk.enqueue(
            Kind::Chat,
            vec!["code".to_string()],
            Some("hello".to_string()),
            Vec::new(),
            Some("s1".to_string()),
            true,
            Path::new("."),
            false,
        );
        let task = desk.tasks.last().expect("chat task enqueued");
        let models: Vec<&str> = task
            .env
            .iter()
            .filter(|(key, _)| key == "KAOS_MODEL")
            .map(|(_, value)| value.as_str())
            .collect();
        assert_eq!(models.len(), 1, "still exactly one entry, from the default");
    }

    #[test]
    fn attachments_are_framed_once_for_every_model_rite() {
        let mut desk = Desk::default();
        desk.attachments.push(Attachment {
            path: PathBuf::from("facts.txt"),
            bytes: 4,
            text: "fact".to_string(),
        });
        let framed = desk.with_attachments("answer");
        assert_eq!(framed.matches("Attached files for context").count(), 1);
        assert!(framed.ends_with("answer"));
    }

    /// A finished chat task in a given state, as the poller would leave one.
    fn finished_chat_task(state: State, output: &[&str]) -> Desk {
        let mut desk = Desk::default();
        desk.tasks.push(Task {
            id: 1,
            kind: Kind::Chat,
            label: "chat".to_string(),
            state,
            lane: Lane::Serial,
            output: output
                .iter()
                .map(|line| (*line).to_string())
                .collect::<Vec<_>>()
                .into(),
            queued_at: Instant::now(),
            started_at: Some(Instant::now()),
            elapsed: Some(Duration::ZERO),
            command: Vec::new(),
            stdin: None,
            env: Vec::new(),
            session: Some("s1".to_string()),
            delivered: false,
            inbox: None,
            detached: None,
            log_read: 0,
            stdin_path: None,
        });
        desk
    }

    #[test]
    fn a_stopped_chat_turn_still_delivers_what_the_model_had_said() {
        // Stopping the model is steering, not undoing: the partial answer and
        // its work trace reach the conversation, marked as stopped, so the
        // reader is never left with their own question and silence.
        let mut desk = finished_chat_task(
            State::Cancelled,
            &[
                "started",
                "\u{1e}FOLD_OPEN\u{1f}model turn 1",
                "model    reading the file",
                "\u{1e}FOLD_CLOSE",
                "chat    final answer",
                "It parses the header",
                "cancelled   by user",
            ],
        );
        let replies = desk.take_chat_replies();
        assert_eq!(replies.len(), 1, "the stopped turn is delivered");
        let (session, body, trace) = &replies[0];
        assert_eq!(session, "s1");
        assert!(body.contains("It parses the header"), "{body:?}");
        assert!(body.contains("stopped mid-answer"), "{body:?}");
        assert!(trace.contains("reading the file"), "the work survives");
    }

    #[test]
    fn a_turn_stopped_before_the_model_spoke_says_exactly_that() {
        let mut desk = finished_chat_task(State::Cancelled, &["started", "cancelled   by user"]);
        let replies = desk.take_chat_replies();
        assert_eq!(replies.len(), 1);
        assert!(replies[0].1.contains("stopped before the model answered"));
    }

    #[test]
    fn a_completed_turn_is_unchanged_by_the_stop_path() {
        let mut desk = finished_chat_task(
            State::Complete,
            &[
                "started",
                "chat    final answer",
                "the whole answer",
                "complete",
            ],
        );
        let replies = desk.take_chat_replies();
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].1, "the whole answer");
        assert!(!replies[0].1.contains("stopped"));
    }

    #[test]
    fn code_command_uses_typed_quorum_and_gate_fields() {
        let mut desk = Desk::default();
        desk.path = "repo".to_string();
        desk.quorum = 3;
        desk.gate = "cargo test".to_string();
        let (args, stdin) = desk.command(Kind::Code, "fix it".to_string());
        assert_eq!(args, ["code", "repo x3 fix it -- cargo test"]);
        assert!(stdin.is_none());
    }
}
