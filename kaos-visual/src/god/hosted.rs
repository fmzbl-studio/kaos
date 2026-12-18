//! A God someone else is running, shown live the moment it is asked for.
//!
//! A God has one writer: whoever holds `workspace.lock`. A background host
//! (`kaos universe run`) holds it for the whole of each turn it runs — four to
//! thirty minutes, measured — and runs its turns back to back, letting go for
//! a few dozen milliseconds between them. A window that would show a God only
//! once it owned it therefore showed "finishing a turn in the background" for
//! as long as the host had work, which on a busy God was all day.
//!
//! So a busy God opens hosted. The tab is built from the same `workspace.json`
//! and transcripts an owner restores, and re-read whenever the host writes
//! them, so a person watches the turn progress — the host's step trace
//! included. It writes none of the files the host owns and runs nothing; what
//! a person does in it reaches the host the way every other surface reaches
//! a God whose lock is held: as rites in the God's own inbox, which the host
//! applies between turns. What the host cannot be asked to do (pause or stop
//! a turn running in its own process, hold, edit, delete) is disabled with
//! the reason, never pretended.
//!
//! **Take over** makes the tab the God's owner: the window marks the God
//! wanted ([`kaos_universe::workspace::want_open`]), so the host starts no new
//! turn in it, tries the lock every half second off the UI thread, and the
//! moment the current turn ends the same tab becomes an ordinary owned
//! workspace, restored from disk under the lock. There is no "stop that turn
//! and take over": a host turn runs inside the host process itself
//! (`runtime_pid` is the host's own pid), and nothing short of stopping the
//! whole host — every God it serves — ends one early.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use kaos_universe::Rite;

/// How often a hosted view looks at the files its host writes. A look is a
/// few `stat`s; only a change costs a read, and that read is off-thread.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// How often a take-over tries the lock.
const TRY_EVERY: Duration = Duration::from_millis(500);

/// How often a waiting take-over rewrites its want-open mark, which lapses
/// on its own after two minutes so a window that went away holds nothing.
const MARK_EVERY: Duration = Duration::from_secs(30);

/// How often a hosted view with no turn on record asks whether the lock is
/// free. Asking takes the lock for an instant, and a host that tried it in
/// that instant would skip the God for a pass, so it is asked rarely.
const PROBE_EVERY: Duration = Duration::from_secs(2);

/// How much of the running turn's step trace the banner keeps.
const TRACE_LINES: usize = 40;
const TRACE_BYTES: u64 = 32 * 1024;

pub(super) const TAKE_OVER_TO_CHANGE: &str =
    "A background host is running this God. Take over to change its settings.";
pub(super) const TAKE_OVER_TO_HOLD: &str =
    "A background host is running this God. Take over to hold or allow its work.";
pub(super) const TAKE_OVER_TO_STOP: &str =
    "A background host is running this turn in its own process, and nothing can stop it \
     midway without stopping the whole host. Take over to stop beings once it ends.";
pub(super) const TAKE_OVER_TO_PAUSE: &str =
    "A background host is running this turn in its own process. Take over to pause beings.";
pub(super) const TAKE_OVER_TO_DELETE: &str =
    "A background host is running this God. Take over to delete agents.";

/// The turn the background host is running in this God, as its workspace
/// records it: a `running` being whose `runtime_pid` is a live process that
/// is not this window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HostTurn {
    pub(super) pid: u32,
    pub(super) being: u64,
    pub(super) name: String,
}

/// Whether a saved being is mid-turn in another live process.
pub(super) fn running_here(agent: &Value) -> bool {
    agent["status"] == "running"
        && agent["runtime_pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .is_some_and(|pid| pid != std::process::id() && kaos_core::processes::pid_alive(pid))
}

fn host_turn(state: &Value) -> Option<HostTurn> {
    state["agents"]
        .as_array()?
        .iter()
        .find(|agent| running_here(agent))
        .map(|agent| HostTurn {
            pid: agent["runtime_pid"].as_u64().unwrap_or_default() as u32,
            being: agent["id"].as_u64().unwrap_or_default(),
            name: agent["name"].as_str().unwrap_or("a being").to_string(),
        })
}

/// What the host last wrote, as cheaply as it can be told: the workspace
/// header, and the directory its transcripts are renamed into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Signature {
    workspace: Option<(SystemTime, u64)>,
    sessions: Option<SystemTime>,
}

fn signature(root: &Path) -> Signature {
    let workspace = std::fs::metadata(root.join("workspace.json"))
        .ok()
        .and_then(|meta| Some((meta.modified().ok()?, meta.len())));
    let sessions = std::fs::metadata(root.join("sessions"))
        .ok()
        .and_then(|meta| meta.modified().ok());
    Signature {
        workspace,
        sessions,
    }
}

/// How long, as a person says it.
fn span(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// A take-over waiting for the lock on its own thread.
struct TakeOver {
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Result<Workspace, String>>,
    marked_at: Instant,
}

/// The hosted half of [`Owner`]: who runs the God, what the view last read,
/// and a take-over in progress.
pub(super) struct Hosted {
    turn: Option<HostTurn>,
    /// When that turn began, as near as the files say: the host writes the
    /// workspace when it claims a turn, and nobody can write it again until
    /// the turn ends.
    turn_since: Option<SystemTime>,
    seen: Signature,
    looked_at: Instant,
    reading: Option<mpsc::Receiver<Result<Workspace, String>>>,
    /// The tail of the running turn's step trace (`headless/<id>.trace`).
    trace: Vec<String>,
    trace_mark: Option<(u64, u64)>,
    /// No turn on record and the lock free: the host has nothing to do here.
    idle: bool,
    probed_at: Instant,
    /// Rites and letters in the God's inboxes, not yet taken by the host.
    waiting: usize,
    /// What this view last sent the host, to say where it went.
    said: Option<String>,
    taking_over: Option<TakeOver>,
}

impl Hosted {
    fn new(turn: Option<HostTurn>, turn_since: Option<SystemTime>, seen: Signature) -> Self {
        Self {
            turn,
            turn_since,
            seen,
            looked_at: Instant::now(),
            reading: None,
            trace: Vec::new(),
            trace_mark: None,
            idle: false,
            probed_at: Instant::now() - PROBE_EVERY,
            waiting: 0,
            said: None,
            taking_over: None,
        }
    }

    /// Stop a waiting take-over. Answers whether there was one, whose
    /// want-open mark the caller must now clear.
    pub(super) fn abandon_take_over(&mut self) -> bool {
        match self.taking_over.take() {
            Some(take_over) => {
                take_over.cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }
}

/// Count the files waiting in a God's two inboxes. Never collects them:
/// collecting is the host's, and removes what it reads.
fn waiting_in(root: &Path) -> usize {
    [
        root.join("universe").join("inbox"),
        root.join("mail").join("inbox"),
    ]
    .iter()
    .filter_map(|dir| std::fs::read_dir(dir).ok())
    .flat_map(|entries| entries.filter_map(Result::ok))
    .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
    .count()
}

/// The last lines of a turn's step trace, read from its tail only.
fn trace_tail(path: &Path) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let length = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = length.saturating_sub(TRACE_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text
        .lines()
        // A tail read from the middle of a file starts mid-line.
        .skip(usize::from(start > 0))
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .map(|line| line.chars().take(400).collect())
        .collect();
    let excess = lines.len().saturating_sub(TRACE_LINES);
    lines.drain(..excess);
    lines
}

impl Workspace {
    /// A view of a God whose lock another process holds, read exactly as that
    /// process last wrote it.
    pub(super) fn open_hosted(root: &Path) -> Result<Self, String> {
        // Taken before the read: a write landing between the two is seen as
        // a change on the next look rather than missed.
        let seen = signature(root);
        let (cwd, state) = Self::read_state(root)?;
        let turn = host_turn(&state);
        let since = turn
            .as_ref()
            .and(seen.workspace)
            .map(|(modified, _)| modified);
        Self::restore(
            cwd,
            root.to_path_buf(),
            Owner::Hosted(Box::new(Hosted::new(turn, since, seen))),
            Some(state),
        )
    }

    /// The owned workspace a take-over becomes, built with the lock in hand
    /// exactly as an ordinary open builds one.
    fn owned_after_take_over(root: &Path, lock: WorkspaceLock) -> Result<Self, String> {
        let (cwd, state) = Self::read_state(root)?;
        let mut workspace =
            Self::restore(cwd, root.to_path_buf(), Owner::Window(lock), Some(state))?;
        workspace.refresh_gods(true);
        workspace.publish_context(&BTreeMap::new())?;
        workspace.refresh_at = Instant::now();
        Ok(workspace)
    }

    fn hosted(&self) -> Option<&Hosted> {
        match &self.owner {
            Owner::Hosted(hosted) => Some(hosted),
            Owner::Window(_) => None,
        }
    }

    fn hosted_mut(&mut self) -> Option<&mut Hosted> {
        match &mut self.owner {
            Owner::Hosted(hosted) => Some(hosted),
            Owner::Window(_) => None,
        }
    }

    /// Why something cannot be done from a hosted view, and what would let it.
    pub(super) fn needs_ownership(&self, what: &str) -> String {
        let running = self
            .hosted()
            .and_then(|hosted| hosted.turn.as_ref())
            .map(|turn| format!(" (it is running {}'s turn)", turn.name))
            .unwrap_or_default();
        format!(
            "{} is run by a background host{running}. Take over to {what}.",
            self.display_name()
        )
    }

    /// One frame of a hosted view: finish a take-over or a read, look for
    /// new writes, and keep the Universe section — read-only — current.
    pub(super) fn hosted_poll(&mut self, ctx: &egui::Context) {
        // The editor builds its host context only for workspaces due a
        // refresh; a view never publishes one, so it is never due.
        self.refresh_at = Instant::now();
        ctx.request_repaint_after(LOOK_EVERY);
        let root = self.root.clone();
        let Some(hosted) = self.hosted_mut() else {
            return;
        };
        // A take-over that got the lock: this tab is the owner from now on.
        if let Some(take_over) = &mut hosted.taking_over {
            match take_over.receiver.try_recv() {
                Ok(Ok(owner)) => {
                    hosted.taking_over = None;
                    self.become_owner(owner);
                    return;
                }
                Ok(Err(error)) => {
                    hosted.taking_over = None;
                    kaos_universe::workspace::unwant_open(&root);
                    self.notice = Some(format!("Could not take this God over: {error}"));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    hosted.taking_over = None;
                    kaos_universe::workspace::unwant_open(&root);
                    self.notice = Some("Could not take this God over: its waiter stopped".into());
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if take_over.marked_at.elapsed() >= MARK_EVERY {
                        kaos_universe::workspace::want_open(&root);
                        take_over.marked_at = Instant::now();
                    }
                }
            }
        }
        let Some(hosted) = self.hosted_mut() else {
            return;
        };
        // A fresh read of what the host wrote.
        let read = match &hosted.reading {
            Some(receiver) => match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("reader stopped".into())),
            },
            None => None,
        };
        if let Some(read) = read {
            hosted.reading = None;
            match read {
                Ok(fresh) => self.adopt(fresh),
                // Read again on the next look. What the view shows stays the
                // last good read, never half of a new one.
                Err(_) => {
                    if let Some(hosted) = self.hosted_mut() {
                        hosted.seen.workspace = None;
                    }
                }
            }
        }
        let Some(hosted) = self.hosted_mut() else {
            return;
        };
        if hosted.looked_at.elapsed() >= LOOK_EVERY {
            hosted.looked_at = Instant::now();
            let now = signature(&root);
            if now != hosted.seen && hosted.reading.is_none() {
                hosted.seen = now;
                let (sender, receiver) = mpsc::channel();
                let repaint = ctx.clone();
                let target = root.clone();
                let spawned = std::thread::Builder::new()
                    .name("god-hosted-read".into())
                    .spawn(move || {
                        let _ = sender.send(Workspace::open_hosted(&target));
                        repaint.request_repaint();
                    });
                if spawned.is_ok() {
                    hosted.reading = Some(receiver);
                }
            }
            // The running turn's own steps, as the host appends them.
            match hosted.turn.as_ref().map(|turn| turn.being) {
                Some(being) => {
                    let path = root.join("headless").join(format!("{being}.trace"));
                    let length = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                    if hosted.trace_mark != Some((being, length)) {
                        hosted.trace = trace_tail(&path);
                        hosted.trace_mark = Some((being, length));
                    }
                    hosted.idle = false;
                }
                None => {
                    hosted.trace.clear();
                    hosted.trace_mark = None;
                    if hosted.taking_over.is_none() && hosted.probed_at.elapsed() >= PROBE_EVERY {
                        hosted.probed_at = Instant::now();
                        hosted.idle = !gods::locked(&root);
                    }
                }
            }
            hosted.waiting = waiting_in(&root);
        }
        // The Universe section reads laws and memory and keeps Abraxas's
        // conversation going; any rite it casts on this God goes through
        // `perform_rite`, which a hosted God sends to its host.
        self.refresh_universe(false);
        self.collect_abraxas();
        self.ask_queued();
        self.refresh_gods(false);
    }

    /// Take a fresh read's God, keeping everything that is this tab's own:
    /// where the person is looking, what they selected, what they typed.
    fn adopt(&mut self, mut fresh: Workspace) {
        std::mem::swap(&mut self.agents, &mut fresh.agents);
        std::mem::swap(&mut self.messages, &mut fresh.messages);
        std::mem::swap(&mut self.controls, &mut fresh.controls);
        std::mem::swap(&mut self.saved_history, &mut fresh.saved_history);
        std::mem::swap(&mut self.watched_runs, &mut fresh.watched_runs);
        std::mem::swap(&mut self.programs, &mut fresh.programs);
        std::mem::swap(&mut self.launches, &mut fresh.launches);
        std::mem::swap(&mut self.network, &mut fresh.network);
        std::mem::swap(&mut self.engine, &mut fresh.engine);
        std::mem::swap(&mut self.god_mail, &mut fresh.god_mail);
        std::mem::swap(&mut self.saved_sessions, &mut fresh.saved_sessions);
        std::mem::swap(&mut self.name, &mut fresh.name);
        self.next_agent = fresh.next_agent;
        self.runs_tagged = fresh.runs_tagged;
        self.enabled = fresh.enabled;
        self.auto = fresh.auto;
        self.program_mode = fresh.program_mode;
        if !self
            .selected_program
            .is_some_and(|id| self.programs.contains_key(&id))
        {
            self.selected_program = fresh.selected_program;
        }
        if !self.agents.contains_key(&self.selected) {
            self.selected = 0;
        }
        if !self.agents.contains_key(&self.target) {
            self.target = 0;
        }
        if self
            .agent_modal
            .is_some_and(|id| !self.agents.contains_key(&id))
        {
            self.agent_modal = None;
        }
        let (turn, since) = match fresh.hosted() {
            Some(read) => (read.turn.clone(), read.turn_since),
            None => (None, None),
        };
        if let Some(hosted) = self.hosted_mut() {
            // The same turn keeps the start it was first seen with; a new one
            // starts its clock, and its trace, again.
            if hosted.turn != turn {
                hosted.turn_since = since;
                hosted.trace.clear();
                hosted.trace_mark = None;
                hosted.probed_at = Instant::now() - PROBE_EVERY;
            }
            hosted.turn = turn;
        }
    }

    /// Become the God's owner in place, keeping this tab's view.
    fn become_owner(&mut self, mut owner: Workspace) {
        owner.face = self.face;
        owner.inspector = self.inspector;
        owner.flow = std::mem::take(&mut self.flow);
        owner.flow_layout = std::mem::take(&mut self.flow_layout);
        owner.workspace_layout = std::mem::take(&mut self.workspace_layout);
        // The Universe section carries a conversation with Abraxas that may
        // still be thinking; it belongs to the tab, not to who writes the God.
        owner.universe = std::mem::take(&mut self.universe);
        if owner.agents.contains_key(&self.selected) {
            owner.selected = self.selected;
        }
        if owner.agents.contains_key(&self.target) {
            owner.target = self.target;
        }
        if !self.input.is_empty() {
            owner.input = std::mem::take(&mut self.input);
        }
        owner.dirty = true;
        owner.took_over = true;
        owner.notice = Some(format!(
            "This window owns {} now. The background host starts none of its turns while it is \
             open here.",
            owner.display_name()
        ));
        std::mem::swap(self, &mut owner);
        // The view that was: it writes nothing on the way out.
        drop(owner);
        kaos_universe::workspace::unwant_open(&self.root);
    }

    /// Ask for this God: the host starts no new turn in it, and the tab
    /// becomes its owner as soon as the lock is free.
    pub(super) fn take_over(&mut self, ctx: &egui::Context) {
        let root = self.root.clone();
        let Some(hosted) = self.hosted_mut() else {
            return;
        };
        if hosted.taking_over.is_some() {
            return;
        }
        kaos_universe::workspace::want_open(&root);
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let stop = Arc::clone(&cancel);
        let repaint = ctx.clone();
        // A spawn that fails drops the sender, and the poll reports it.
        let _ = std::thread::Builder::new()
            .name("god-take-over".into())
            .spawn(move || loop {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                match WorkspaceLock::try_acquire(&root) {
                    Ok(Some(lock)) => {
                        if stop.load(Ordering::Relaxed) {
                            // Cancelled while it waited: let go untouched.
                            return;
                        }
                        let _ = sender.send(Workspace::owned_after_take_over(&root, lock));
                        repaint.request_repaint();
                        return;
                    }
                    Ok(None) => std::thread::sleep(TRY_EVERY),
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        repaint.request_repaint();
                        return;
                    }
                }
            });
        hosted.taking_over = Some(TakeOver {
            cancel,
            receiver,
            marked_at: Instant::now(),
        });
        hosted.said = None;
    }

    pub(super) fn cancel_take_over(&mut self) {
        let root = self.root.clone();
        if self.hosted_mut().is_some_and(Hosted::abandon_take_over) {
            kaos_universe::workspace::unwant_open(&root);
        }
    }

    /// Leave a rite where the host applies rites between turns, and wake it.
    /// Only the rites a host can carry out with no window go; the rest would
    /// sit in the inbox until somebody owned the God, which is the take-over.
    pub(super) fn rite_through_host(&mut self, rite: &Rite) -> Result<String, String> {
        if !matches!(
            rite,
            Rite::Invoke { .. }
                | Rite::Charge { .. }
                | Rite::PushQueue { .. }
                | Rite::Bind { .. }
                | Rite::Consecrate { .. }
                | Rite::Attune { .. }
                | Rite::Resume { .. }
        ) {
            return Err(self.needs_ownership(&rite.describe()));
        }
        kaos_universe::delivery::post(
            &self.root.join("universe").join("inbox"),
            std::slice::from_ref(rite),
        )?;
        kaos_universe::host::wake(&self.gods_store());
        let when = match self.hosted().and_then(|hosted| hosted.turn.as_ref()) {
            Some(turn) => format!("when {}'s turn ends", turn.name),
            None => "on its next pass".to_string(),
        };
        let said = format!(
            "{} — in the host's inbox; it is applied {when}.",
            rite.describe()
        );
        let waiting = waiting_in(&self.root);
        if let Some(hosted) = self.hosted_mut() {
            hosted.said = Some(said.clone());
            hosted.waiting = waiting;
        }
        Ok(said)
    }

    /// Leave universe-scoped rites where the background host already looks
    /// for them. Unlike a workspace edit, this is safe while the host owns
    /// the lock: the host consumes the inbox between its passes.
    pub(super) fn universe_rites_through_host(
        &mut self,
        inbox: &Path,
        rites: &[Rite],
    ) -> Result<String, String> {
        if rites.is_empty() {
            return Err("the ritual has no rites".into());
        }
        kaos_universe::delivery::post(inbox, rites)?;
        kaos_universe::host::wake(&self.gods_store());
        let when = match self.hosted().and_then(|hosted| hosted.turn.as_ref()) {
            Some(turn) => format!("when {}'s turn ends", turn.name),
            None => "on its next pass".to_string(),
        };
        let said = format!(
            "{} universe rite(s) in the host's inbox; applied {when}.",
            rites.len()
        );
        let waiting = waiting_in(&self.root);
        if let Some(hosted) = self.hosted_mut() {
            hosted.said = Some(said.clone());
            hosted.waiting = waiting;
        }
        Ok(said)
    }

    /// Charge a being through the host: the same charge an owner's chat
    /// would queue, applied by the host between turns.
    pub(super) fn send_to_host(&mut self, being: u64, text: &str) -> Result<String, String> {
        if text.trim().is_empty() {
            return Err("message is empty".into());
        }
        let rite = Rite::Charge {
            god: self.god_id(),
            being: being.to_string(),
            message: text.to_string(),
        };
        self.rite_through_host(&rite)
    }

    /// The chat's Send, hosted: the draft goes to God through the host.
    pub(super) fn submit_to_host(&mut self, interrupt: bool) -> Result<(), String> {
        if interrupt {
            return Err(self.needs_ownership("interrupt its turn"));
        }
        let routed = if self.target == 0 {
            self.input.clone()
        } else {
            format!(
                "Relay this message through the management tree to agent {} and coordinate its response:\n{}",
                self.target, self.input
            )
        };
        self.send_to_host(0, &routed)?;
        self.input.clear();
        Ok(())
    }

    /// A being control, hosted. Resuming (or retrying) is a rite the host
    /// applies; pausing and stopping reach a running turn only from inside
    /// the process running it.
    pub(super) fn control_through_host(&mut self, id: u64, action: &str) -> Result<Value, String> {
        let agent = self.agents.get(&id).ok_or("unknown agent")?;
        let name = agent.name.clone();
        match action {
            "resume" | "retry" if agent.status == "running" => Err(format!(
                "{name} is running a turn in the background host right now"
            )),
            "resume" | "retry" => {
                let said = self.rite_through_host(&Rite::Resume {
                    god: self.god_id(),
                    being: id.to_string(),
                })?;
                Ok(json!({"agent":id,"status":"sent","sent":said}))
            }
            _ => Err(self.needs_ownership(&format!("{action} {name}"))),
        }
    }

    /// A Multiverse order, hosted.
    pub(super) fn obey_through_host(&mut self, order: &Order) -> Result<String, String> {
        match order {
            Order::Agent { id, action } => self
                .control_through_host(*id, action)
                .map(|result| result["sent"].as_str().unwrap_or_default().to_string()),
            Order::RenameAgent { .. } => Err(self.needs_ownership("rename its agents")),
            Order::Retask { .. } => Err(self.needs_ownership("change an assignment")),
            Order::Rename(_) => Err(self.needs_ownership("rename it")),
            Order::Auto(_) => Err(self.needs_ownership("change Auto")),
            Order::Hold(_) => Err(self.needs_ownership("hold its work")),
            Order::StopAll => Err(self.needs_ownership("stop its beings")),
        }
    }

    /// Everything a person could edit in this God, as one number. A hosted
    /// frame that changes it changed the God in memory without any way to
    /// save it, and is undone.
    pub(super) fn model_mark(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for agent in self.agents.values() {
            agent.saved().to_string().hash(&mut hasher);
            agent.session_mark().hash(&mut hasher);
        }
        (
            self.enabled,
            self.auto,
            self.next_agent,
            &self.name,
            self.messages.len(),
            self.controls.len(),
            self.engine.executions.len(),
            self.god_mail.len(),
            self.watched_runs.len(),
            self.network.links.len(),
            self.network.messages.len(),
        )
            .hash(&mut hasher);
        for program in self.programs.values() {
            (program.id, program.revisions.len()).hash(&mut hasher);
        }
        for launch in &self.launches {
            (launch.id, &launch.status).hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Undo an edit a hosted frame made, from what the host last wrote.
    pub(super) fn refuse_hosted_edit(&mut self) {
        let refusal = self.needs_ownership("change that");
        match Workspace::open_hosted(&self.root) {
            Ok(fresh) => {
                self.adopt(fresh);
                self.notice = Some(format!("Nothing was changed. {refusal}"));
            }
            Err(error) => {
                self.notice = Some(format!(
                    "{refusal} The change was not saved, and re-reading the God failed: {error}"
                ));
            }
        }
    }

    /// The banner over a hosted God: whose it is, what it is doing, and the
    /// way to make it this window's.
    pub(super) fn hosted_banner(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Some(hosted) = self.hosted() else {
            return;
        };
        let since = hosted.turn_since.and_then(|at| at.elapsed().ok()).map(span);
        let headline = match (&hosted.turn, since) {
            (Some(turn), Some(since)) => format!(
                "Live view · the background host (pid {}) is running {}'s turn · {since}",
                turn.pid, turn.name
            ),
            (Some(turn), None) => format!(
                "Live view · the background host (pid {}) is running {}'s turn",
                turn.pid, turn.name
            ),
            (None, _) if hosted.idle => {
                "Live view · the background host is idle here — this God is free to take over"
                    .to_string()
            }
            (None, _) => "Live view · another process holds this God (a background host \
                          between turns, or another window)"
                .to_string(),
        };
        let being = hosted
            .turn
            .as_ref()
            .map_or_else(|| "the host".to_string(), |turn| turn.name.clone());
        let taking_over = hosted.taking_over.is_some();
        let waiting = hosted.waiting;
        let said = hosted.said.clone();
        let trace = hosted.trace.clone();
        let running = hosted.turn.is_some();
        let mut take = false;
        let mut cancel = false;
        egui::Frame::none()
            .fill(crate::role_wash(ink.accent, 22))
            .stroke(crate::UiStroke::new(1.0, crate::role_wash(ink.accent, 80)))
            .rounding(8.0)
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&headline).strong());
                });
                ui.colored_label(
                    ink.secondary,
                    "Read live from the files its host writes. Messages and resumes go to the \
                     host's inbox and are applied between turns; pausing, stopping and editing \
                     need this window to own the God.",
                );
                if waiting > 0 {
                    ui.colored_label(
                        ink.secondary,
                        format!("{waiting} message(s) waiting in the host's inbox"),
                    );
                }
                if let Some(said) = &said {
                    ui.colored_label(ink.faint, format!("Sent: {said}"));
                }
                ui.horizontal_wrapped(|ui| {
                    if taking_over {
                        ui.spinner();
                        ui.label(if running {
                            format!(
                                "Taking over when {being}'s current turn ends — no new \
                                 background turns start here."
                            )
                        } else {
                            "Taking over as soon as the lock is free — no new background \
                             turns start here."
                                .to_string()
                        });
                        cancel = ui
                            .button("Cancel")
                            .on_hover_text("Stay a live view and let the host run this God again")
                            .clicked();
                    } else {
                        take = ui
                            .add(
                                egui::Button::new(egui::RichText::new("Take over").strong())
                                    .fill(crate::role_wash(ink.accent, 60)),
                            )
                            .on_hover_text(
                                "Own this God in this window. The host starts no new turn here, \
                                 and this tab becomes the owner the moment the current turn ends.",
                            )
                            .clicked();
                    }
                });
                if !trace.is_empty() {
                    egui::CollapsingHeader::new(format!("What {being} is doing"))
                        .id_salt("god-hosted-trace")
                        .default_open(true)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("god-hosted-trace-scroll")
                                .max_height(160.0)
                                .stick_to_bottom(true)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for line in &trace {
                                        ui.label(egui::RichText::new(line).monospace().small());
                                    }
                                });
                        });
                }
            });
        ui.add_space(6.0);
        if take {
            self.take_over(ui.ctx());
        }
        if cancel {
            self.cancel_take_over();
        }
    }

    /// Whether a take-over is waiting for the lock.
    #[cfg(test)]
    pub(super) fn taking_over(&self) -> bool {
        self.hosted()
            .is_some_and(|hosted| hosted.taking_over.is_some())
    }

    #[cfg(test)]
    pub(super) fn host_turn_name(&self) -> Option<String> {
        self.hosted()
            .and_then(|hosted| hosted.turn.as_ref())
            .map(|turn| turn.name.clone())
    }
}
