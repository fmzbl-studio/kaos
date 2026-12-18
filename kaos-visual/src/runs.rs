//! Process-backed Rebis run supervision for the visual Runs tab.
//!
//! The terminal and visual frontends launch the same `kaos rebis run` command.
//! This module owns only frontend-neutral lifecycle state and process control;
//! egui rendering remains in `lib.rs`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kaos_core::retained::RetainedLog;

use crate::process::{Event, Job, Launch};

pub(crate) use kaos_core::run_model::{Authority, Lane, Lineage, Mode, Scope, State};
pub(crate) use kaos_core::think::Think;

mod logs;

const MAX_RUN_HISTORY: usize = 128;

/// Serialises every test in this crate that points the process registry at a
/// scratch directory.
///
/// `KAOS_PROCESSES_DIR` is process-wide and `cargo test` runs this crate's
/// tests on separate threads of one process, so two of them aiming it at
/// different directories at once is a real race rather than a hypothetical
/// one — one test's registry vanishes mid-assertion into the other's. Declared
/// here rather than inside either module's `tests` because both `runs` and
/// `actions` need the same lock, and two locks would not be one.
#[cfg(test)]
pub(crate) static REGISTRY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// How far back into a finished run's stream to look for the `OUTCOME` block
/// that says it ran to completion.
///
/// A detached run is never waited for, so it has no exit code anybody here can
/// read — its own last words are the only evidence of how it ended. The block
/// is followed by at most a handful of diagnostic lines, so this is generous;
/// scanning the whole log would let an `outcome` line from a PREVIOUS process
/// of a restarting run answer for this one.
const FINAL_LINES: usize = 24;

/// The mind a run uses when the desk has not named one.
///
/// Read at queue time rather than once when the desk is built, so a binding
/// changed in Settings applies to the next run started rather than to the next
/// window opened. `sim` when nothing is configured: an unconfigured desk
/// answers deterministically instead of failing at the first prompt.
/// The model a conversation that stores `stored` actually talks to.
///
/// Empty follows `KAOS_MODEL` as it is at the moment of asking — the default
/// of every chat and of Abraxas. `sim` does too: it is what a conversation
/// captured when it was opened while `KAOS_MODEL` was empty, never a choice
/// anybody made in the window, and treating it as one left such a chat on
/// the offline provider forever after the setting was filled in.
pub(crate) fn effective_model(stored: &str) -> String {
    if follows_default(stored) {
        configured_model()
    } else {
        stored.trim().to_string()
    }
}

/// How an unchosen model is shown: it IS `KAOS_MODEL`, so it is named as
/// that, with the value the setting holds — or plainly unset, so nobody reads
/// the offline provider behind an empty setting as a choice.
pub(crate) fn default_label() -> String {
    match kaos_core::config::setting("KAOS_MODEL") {
        Some(model) => format!("KAOS_MODEL \u{00b7} {model}"),
        None => "KAOS_MODEL (not set in Settings)".to_string(),
    }
}

/// Whether a stored model means "whatever KAOS_MODEL says".
pub(crate) fn follows_default(stored: &str) -> bool {
    let stored = stored.trim();
    stored.is_empty() || stored.eq_ignore_ascii_case("sim")
}

pub(crate) fn configured_model() -> String {
    // Resolved: the roles are model variables, and a new run, chat or God
    // bound to `chaos:expert` means the mind that role names on this machine,
    // spelled exactly as the programs that ask for the role would spell it.
    kaos_agent::provider::global_model()
}

#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub(crate) id: u64,
    /// Durable origin; row numbers alone can be reused after deleting history.
    pub(crate) god_workspace: Option<PathBuf>,
    /// The registry id, when this run was detached. A detached run keeps a row
    /// here — it is still one of your runs, and hiding it made "background"
    /// mean "gone". What differs is where control comes from: this window
    /// holds no pipe to it, so stopping goes through the registry by pid
    /// rather than down a channel the process is not listening to.
    pub(crate) detached: Option<String>,
    /// The registry record for this run's process, whoever owns it.
    ///
    /// Distinct from `detached`, which means "this row has no pipe, control it
    /// through the registry". This one is just identity: every `kaos rebis run`
    /// registers itself, so a foreground job has a record too — and until this
    /// field existed the desk had no way to know WHICH, because the child minted
    /// its own id. `pick_up_orphans` then found that record unclaimed and seated
    /// a SECOND row for the same process: one row streaming from the pipe, one
    /// row reading a registry log nothing was writing, stuck on "waiting for
    /// stream output" for the life of the run. That is the duplicate row.
    ///
    /// So the desk claims the identity before the spawn ([`kaos_core::processes::reserve_id`]),
    /// states it in the child's environment, and mirrors every line it reads
    /// into that record's log. One process, one row, and a stream that survives
    /// this window closing.
    pub(crate) registry: Option<String>,
    /// The operating system's pid for a detached run. Shown because a
    /// background process is the one kind you may need to find from outside
    /// Kaos entirely — in `ps`, in Activity Monitor, in a `kill`.
    pub(crate) pid: Option<u32>,
    /// Bytes of the detached run's log already folded into `output`. A
    /// detached child writes to the registry's log rather than to a pipe this
    /// window holds, so its row is filled by re-reading that file from where
    /// the last read stopped.
    pub(crate) log_read: u64,
    /// Terminal streams are drained once, then archive rows do no log I/O.
    log_finished: bool,
    /// Which revision of `output` is on disk, and whether the terminal state
    /// was written. Both, because a run settles once but grows many times.
    pub(crate) persisted_lines: usize,
    persisted_at: Option<Instant>,
    pub(crate) persisted_terminal: bool,
    pub(crate) source: String,
    /// The on-disk file `source` was read from, if there is one. Used only to
    /// find that project's own `settings.env` before this run starts — never
    /// to re-read the program from, since `source` may hold edits the file on
    /// disk does not. See [`Runs::start`] and [`Runs::detach`].
    pub(crate) source_path: Option<PathBuf>,
    /// The directory this run was launched in. It belongs to the run, not the
    /// desk: changing the editor directory only affects later submissions.
    pub(crate) working_dir: PathBuf,
    pub(crate) input: String,
    pub(crate) scope: Scope,
    pub(crate) lane: Lane,
    pub(crate) mode: Mode,
    pub(crate) think: Think,
    /// Which mind this run answers with, as a selector
    /// [`kaos_agent::provider::Spec::parse`] understands (`claude:opus5`,
    /// `ollama:qwen3:4b`, `sim`).
    ///
    /// Held per run, and resolved when the run is QUEUED rather than read from
    /// the configuration when it starts. Two reasons, the same shape as the
    /// thinking level beside it: a run keeps the mind it was queued with even
    /// if the desk — or Settings — is changed while it waits in the lane, and
    /// two runs on two models is an ordinary thing to want from one desk.
    pub(crate) model: String,
    /// Heal this run's failures instead of pausing for a person.
    ///
    /// Captured when the run is queued, like every other stance here: a desk
    /// toggled afterwards must not start healing a run somebody chose to
    /// supervise, nor stop healing one they did not. See [`kaos_core::auto`].
    pub(crate) auto: bool,
    /// How many times this run has already been healed, and when the next heal
    /// falls due.
    ///
    /// On the run rather than on the desk because the budget is per piece of
    /// work: one run failing six times is a run to give up on, and it must not
    /// spend the allowance of the five beside it that are fine.
    pub(crate) heals: usize,
    heal_at: Option<Instant>,
    /// Run inside a live chat rather than headless — see `--chat`.
    pub(crate) as_chat: bool,
    /// What this run's `(&: path)` may read.
    pub(crate) access: kaos_core::run_model::Access,
    /// Whether this run's shell actions may elevate.
    pub(crate) elevation: kaos_core::run_model::Elevation,
    pub(crate) state: State,
    pub(crate) output: RetainedLog,
    pub(crate) expanded: bool,
    pub(crate) queued_at: Instant,
    /// When the run left the queue and was admitted to work — the dispatch
    /// protocol's lease grant. `None` until the scheduler admits it, so the
    /// queued and held stretches stay separable.
    pub(crate) held_at: Option<Instant>,
    /// When the run's process actually began turning — the lease's working
    /// window. `None` until the first step starts, so held and working time
    /// never blur.
    pub(crate) working_started_at: Option<Instant>,
    pub(crate) started_at: Option<Instant>,
    pub(crate) elapsed: Option<Duration>,
    pub(crate) paused: bool,
    pub(crate) pause_reason: Option<String>,
    paused_at: Option<Instant>,
    paused_total: Duration,
    pub(crate) step_clock: kaos_core::run_model::StepClock,
    pub(crate) token_ledger: kaos_core::run_model::TokenLedger,
    temp_source: Option<PathBuf>,
    /// Where this run's child looks for a value delivered to an `&` port. One
    /// file per run, named in the child's environment; see
    /// [`kaos_workspace::rebis_inlet`] for the one-delivery-per-file protocol.
    inlet_path: Option<PathBuf>,
    /// Where this run's child asks for runs beneath it. Drained as the run
    /// streams; see [`kaos_core::nest`].
    nest_path: Option<PathBuf>,
    /// What the reader is typing for the port this run is stopped on. Held per
    /// run so switching between two waiting runs cannot deliver one's answer to
    /// the other.
    pub(crate) input_draft: String,
    /// Where this run sits in the tree of runs. A run an agent opened from
    /// inside another is that run's child; the shared model in
    /// [`kaos_core::run_model`] answers how deep it is and what it belongs
    /// under, so both frontends draw the same tree.
    pub(crate) lineage: Lineage,
}

impl Run {
    pub(crate) const fn parallel(&self) -> bool {
        self.lane.parallel()
    }

    /// The `&` port this run is stopped waiting on, if it is waiting on one.
    ///
    /// A run pauses for several reasons — a transient provider error, a manual
    /// pause — and only this one can be answered, so the port name is what
    /// distinguishes "waiting for you" from "waiting for something else".
    pub(crate) fn awaiting_port(&self) -> Option<&str> {
        if !self.paused {
            return None;
        }
        kaos_workspace::rebis_inlet::awaited_port(self.pause_reason.as_deref()?)
    }

    /// What the model said just before it stopped to ask.
    ///
    /// The port is an identifier, not a question — a bare `(&)` carries no
    /// text at all — so a field labelled only with the port asked a person to
    /// answer something they could not see. The question is the last thing the
    /// run wrote, and this is it: the trailing output lines, skipping the
    /// harness's own bookkeeping.
    pub(crate) fn awaited_question(&self) -> Vec<String> {
        const KEEP: usize = 6;
        // The port itself, when the program built one with `(&: ($ ASK …))`.
        // That is the author speaking directly at the stop, for free, and it
        // beats anything inferred from output or source.
        if let Some(port) = self.awaiting_port() {
            if port.contains(' ') {
                return port.lines().map(str::to_string).collect();
            }
        }
        let spoken = self.spoken_question(KEEP);
        if !spoken.is_empty() {
            return spoken;
        }
        // Nothing was said. An `(&)` that runs before any prompt — which is
        // where an authority question belongs, so a person is not kept waiting
        // behind the machine's own work — has no output to have asked in, and
        // in Rebis a quoted string IS a model call, so the program cannot
        // cheaply print one. What it does have is the comment its author wrote
        // above the ask, which is the question in every practical sense.
        self.question_from_source()
    }

    /// The comment block immediately above the first `(&)` in the source.
    ///
    /// Free, and truthful: it is what the person who wrote the program said
    /// about this stop, sitting where they said it.
    fn question_from_source(&self) -> Vec<String> {
        let lines: Vec<&str> = self.source.lines().collect();
        let Some(at) = lines.iter().position(|line| line.contains("(&)")) else {
            return Vec::new();
        };
        let mut said: Vec<String> = Vec::new();
        for line in lines[..at].iter().rev() {
            let trimmed = line.trim();
            let Some(text) = trimmed.strip_prefix(';') else {
                if trimmed.is_empty() && said.is_empty() {
                    continue;
                }
                break;
            };
            let text = text.trim();
            // The rule-off lines authors draw with box characters are
            // punctuation, not speech — including a section heading with a
            // rule drawn through it, which is why "all non-alphanumeric" was
            // not enough: `── the question ──────` has words in it and is
            // still furniture.
            let ruled = text.chars().collect::<Vec<_>>().windows(6).any(|run| {
                run.iter()
                    .all(|c| matches!(c, '\u{2500}'..='\u{257f}' | '-' | '=' | '_'))
            });
            if ruled || text.chars().all(|c| !c.is_alphanumeric()) {
                if said.is_empty() {
                    continue;
                }
                break;
            }
            said.push(text.to_string());
        }
        said.truncate(8);
        said.reverse();
        said
    }

    /// The tail of what the run actually said, when it said anything.
    fn spoken_question(&self, keep: usize) -> Vec<String> {
        let _ = keep;
        self.output
            .iter()
            .rev()
            .filter(|line| {
                let line = line.trim();
                !line.is_empty()
                    && !line.starts_with("paused")
                    && !line.starts_with("resumed")
                    && !line.starts_with("event ")
                    && !line.starts_with("firing ")
            })
            .take(keep)
            .map(|line| line.trim_end().to_string())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    /// The fork this run is stopped at, if the port it awaits names one.
    pub(crate) fn awaiting_fork(&self) -> Option<kaos_core::binary::Fork> {
        kaos_core::binary::parse(self.awaiting_port()?)
    }

    /// What this run is called in a list: its state, and whether it left the
    /// window. A background run reads `RUNNING · background` so it is never
    /// mistaken for one this pane can pause.
    /// The background mark on its own, for a line that shows the spinner.
    ///
    /// `star::spinning` replaces the whole label with the turning star while a
    /// run is working, which threw this away exactly when it mattered: a
    /// running background run looked like every other running run. Appending
    /// it keeps the animation and the fact.
    /// This run as a record that survives the window closing.
    ///
    /// Header lines, then the output verbatim after a blank line — the same
    /// shape a session uses, and for the same reason: a format a person can
    /// read in a text editor when something has gone wrong with the program
    /// that writes it.
    pub(crate) fn encode(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("id: {}\n", self.id));
        if let Some(owner) = &self.god_workspace {
            out.push_str(&format!("god_workspace: {}\n", serde_json::json!(owner)));
        }
        out.push_str(&format!("state: {}\n", self.state.label(false)));
        out.push_str(&format!("mode: {}\n", self.mode.label()));
        out.push_str(&format!("scope: {}\n", self.scope.label()));
        out.push_str(&format!(
            "lane: {}\n",
            if self.lane.parallel() {
                "parallel"
            } else {
                "serial"
            }
        ));
        out.push_str(&format!("think: {}\n", self.think.label()));
        out.push_str(&format!("auto: {}\n", self.auto));
        out.push_str(&format!("chat: {}\n", self.as_chat));
        out.push_str(&format!("access: {}\n", self.access.label()));
        out.push_str(&format!("elevation: {}\n", self.elevation.label()));
        // The binding, so a bundle resumed here or on another machine answers
        // with the mind it was exported on rather than with the importing
        // desk's default.
        out.push_str(&format!("model: {}\n", self.model));
        out.push_str(&format!("cwd: {}\n", self.working_dir.display()));
        // The file the source came from, when there was one — narrower than
        // `cwd` whenever the program lives in a subdirectory of the project,
        // and the one `program_root` prefers. Without this line a restart
        // drops it, `start` falls back to `cwd`, and a resumed run that isn't
        // at the project's own root goes looking for its local imports in the
        // wrong directory — undefined macros, not a path error.
        if let Some(source_path) = &self.source_path {
            out.push_str(&format!("source_path: {}\n", source_path.display()));
        }
        if let Some(process) = &self.detached {
            out.push_str(&format!("detached: {process}\n"));
        }
        if let Some(pid) = self.pid {
            out.push_str(&format!("pid: {pid}\n"));
        }
        out.push_str(&format!("source_bytes: {}\n", self.source.len()));
        out.push('\n');
        out.push_str(&self.source);
        out.push_str("\n\u{241e}\n");
        for line in self.output.iter() {
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    /// Read a run back from what `encode` wrote.
    ///
    /// A restored run is history: it is never `Running`, because this desk
    /// holds no pipe to whatever wrote it. A detached one is corrected on the
    /// next poll from the registry, which is the only thing that knows.
    pub(crate) fn decode(id: u64, body: &str) -> Option<Self> {
        let (head, rest) = body.split_once("\n\n")?;
        let (source, tail) = rest.split_once("\n\u{241e}\n")?;
        let mut run = Self::from_parts(id, source, "", tail.lines().map(str::to_string).collect());
        for line in head.lines() {
            let Some((key, value)) = line.split_once(": ") else {
                continue;
            };
            match key {
                "god_workspace" => run.god_workspace = serde_json::from_str(value).ok(),
                "detached" => run.detached = Some(value.to_string()),
                "pid" => run.pid = value.parse().ok(),
                // `encode` always writes these; without reading them back a
                // restored row silently reverted to `from_parts`'s defaults —
                // `Mode::Dry`, no provider, no tools — regardless of what it
                // was actually launched with. A row restored at startup, or
                // resumed after this desk reloaded it, then ran in a mode
                // guaranteed to answer every prompt with nothing: not a
                // timeout, not a broken model, just the wrong mode silently
                // substituted for the real one.
                "mode" => {
                    run.mode = match value {
                        "dry" => Mode::Dry,
                        "chaos" => Mode::Chaos,
                        _ => Mode::Direct,
                    };
                }
                "scope" => {
                    run.scope = match value {
                        "block" => Scope::Block,
                        _ => Scope::Program,
                    };
                }
                "lane" => {
                    run.lane = if value == "parallel" {
                        Lane::Parallel
                    } else {
                        Lane::Serial
                    }
                }
                "think" => {
                    run.think = match value {
                        "low" => Think::Low,
                        "medium" => Think::Medium,
                        "high" => Think::High,
                        _ => Think::Off,
                    }
                }
                "auto" => run.auto = value == "true",
                "chat" => run.as_chat = value == "true",
                "access" => {
                    run.access = match value {
                        "extended" => kaos_core::run_model::Access::Extended,
                        "anywhere" => kaos_core::run_model::Access::Anywhere,
                        _ => kaos_core::run_model::Access::Confined,
                    }
                }
                "elevation" => {
                    run.elevation = if value == "sudo allowed" {
                        kaos_core::run_model::Elevation::Permitted
                    } else {
                        kaos_core::run_model::Elevation::Refused
                    }
                }
                // A bundle written before this line existed has none, and
                // `from_parts` has already left the importing machine's own
                // binding there — which is the right answer for a run whose
                // own is simply unknown.
                "model" if !value.trim().is_empty() => run.model = value.trim().to_string(),
                "cwd" if !value.trim().is_empty() => run.working_dir = PathBuf::from(value),
                "source_path" if !value.trim().is_empty() => {
                    run.source_path = Some(PathBuf::from(value));
                }
                _ => {}
            }
        }
        run.state = State::Complete;
        run.persisted_lines = run.output.revision();
        run.persisted_terminal = true;
        Some(run)
    }

    pub(crate) fn detached_mark(&self) -> String {
        match (&self.detached, self.pid) {
            (Some(_), Some(pid)) => format!(" \u{00b7} background \u{00b7} pid {pid}"),
            (Some(_), None) => " \u{00b7} background".to_string(),
            (None, _) => String::new(),
        }
    }

    pub(crate) fn status_label(&self) -> String {
        let base = self.state.label(self.paused);
        match (&self.detached, self.pid) {
            (Some(_), Some(pid)) => format!("{base} \u{00b7} background \u{00b7} pid {pid}"),
            (Some(_), None) => format!("{base} \u{00b7} background"),
            (None, _) => base.to_string(),
        }
    }

    pub(crate) fn preview(&self) -> String {
        self.source
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("(empty)")
            .trim()
            .chars()
            .take(72)
            .collect()
    }

    pub(crate) fn elapsed(&self) -> Duration {
        if let Some(elapsed) = self.elapsed {
            return elapsed;
        }
        let Some(started) = self.started_at else {
            return self.queued_at.elapsed();
        };
        let end = self.paused_at.unwrap_or_else(Instant::now);
        end.saturating_duration_since(started)
            .saturating_sub(self.paused_total)
    }

    pub(crate) fn timer(&self) -> String {
        kaos_core::run_model::clock(self.elapsed())
    }

    /// A run assembled from parts rather than from a launch — a restored
    /// record, or a fixture. Not `Running`: nothing here is driving it.
    pub(crate) fn from_parts(
        id: u64,
        source: impl Into<String>,
        input: impl Into<String>,
        output: Vec<String>,
    ) -> Self {
        let now = Instant::now();
        Self {
            id,
            god_workspace: None,
            detached: None,
            registry: None,
            pid: None,
            log_read: 0,
            log_finished: false,
            persisted_lines: 0,
            persisted_at: None,
            persisted_terminal: false,
            source: source.into(),
            source_path: None,
            working_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            input: input.into(),
            scope: Scope::Program,
            lane: Lane::Serial,
            mode: Mode::Dry,
            think: Think::Off,
            model: configured_model(),
            auto: false,
            heals: 0,
            heal_at: None,
            as_chat: false,
            access: kaos_core::run_model::Access::default(),
            elevation: kaos_core::run_model::Elevation::default(),
            state: State::Complete,
            lineage: Lineage::root(),
            nest_path: None,
            output: output.into(),
            expanded: false,
            queued_at: now,
            held_at: Some(now),
            working_started_at: Some(now),
            started_at: Some(now),
            elapsed: Some(Duration::from_secs(1)),
            paused: false,
            pause_reason: None,
            paused_at: None,
            paused_total: Duration::ZERO,
            step_clock: kaos_core::run_model::StepClock::default(),
            token_ledger: kaos_core::run_model::TokenLedger::default(),
            temp_source: None,
            inlet_path: None,
            input_draft: String::new(),
        }
    }
}

/// The choices a launch is made with, apart from the program itself.
///
/// Named as a group because there are two places they can come from and it
/// matters which: a NEW run takes the desk's current pickers, and a RESUMED one
/// takes the ones its own run was launched with. Resuming a run on today's desk
/// defaults is not resuming that run — it is starting a different one under its
/// name, in a mode nobody chose for it.
pub(crate) struct Stance {
    pub(crate) mode: Mode,
    pub(crate) auto: bool,
    pub(crate) think: Think,
    pub(crate) model: String,
    pub(crate) access: kaos_core::run_model::Access,
    pub(crate) elevation: kaos_core::run_model::Elevation,
    pub(crate) as_chat: bool,
}

/// Shared state shown by one singleton Runs tab.
/// The saved runs a desk will actually keep: the newest up to the history cap,
/// and any older one whose process is still alive, so it reconnects to its row.
///
/// Older records are never read past their header. Reading them all cost seconds
/// and hundreds of megabytes, only for `prune_history` to drop them moments later.
fn read_saved_runs() -> Vec<Run> {
    use kaos_core::run_model::store;
    let live = kaos_core::processes::running();
    let names_a_live_process = |head: &str| {
        let header = head.split_once("\n\n").map_or(head, |(header, _)| header);
        !head.contains("\n\n")
            || header.lines().any(|line| match line.split_once(": ") {
                Some(("detached", id)) => live.iter().any(|record| record.id == id),
                Some(("pid", pid)) => live.iter().any(|record| pid == record.pid.to_string()),
                _ => false,
            })
    };
    store::ids()
        .into_iter()
        .enumerate()
        .filter(|(newest, id)| {
            *newest < MAX_RUN_HISTORY
                || store::head(*id).is_none_or(|head| names_a_live_process(&head))
        })
        .filter_map(|(_, id)| Run::decode(id, &store::body(id)?))
        .collect()
}

pub(crate) struct Desk {
    pub(crate) runs: Vec<Run>,
    /// Show only runs a person started, hiding the ones runs opened themselves.
    ///
    /// `rebis-money` opens a run per round and each of those opens more beneath
    /// it, so a list that shows everything is mostly work nobody asked to watch.
    /// `Lineage::root` already names the distinction — "a run started by a
    /// person rather than by another run" — and this is that predicate with a
    /// checkbox on it.
    pub(crate) mine_only: bool,
    /// When the registry was last swept for runs this desk did not start.
    ///
    /// `None` until the first sweep, so opening the desk adopts what is already
    /// running without waiting. See `pick_up_orphans` for why this is throttled
    /// at all — the check costs a subprocess per record on macOS.
    last_orphan_scan: Option<std::time::Instant>,
    orphan_scan: Option<std::sync::mpsc::Receiver<(usize, Vec<kaos_core::processes::Record>)>>,
    /// Saved runs still being read, off the window's thread. See `restore_behind`.
    restoring: Option<std::sync::mpsc::Receiver<Vec<Run>>>,
    jobs: Vec<Job>,
    log_reader: Option<std::sync::mpsc::Receiver<Vec<logs::Readout>>>,
    log_cursor: usize,
    job_cursor: usize,
    persist_cursor: usize,
    next_log_poll: Option<Instant>,
    next_id: u64,
    pub(crate) selected: Option<u64>,
    pub(crate) input: String,
    pub(crate) draft_source: String,
    pub(crate) scope: Scope,
    pub(crate) mode: Mode,
    pub(crate) think: Think,
    /// The mind new runs are queued with, or empty to follow the configured
    /// `KAOS_MODEL`.
    ///
    /// Empty rather than seeded at startup: Settings can rebind `KAOS_MODEL`
    /// while this window is open, and a picker filled in once when the desk was
    /// created would go on offering a binding the reader had already replaced —
    /// silently, since the field would look like a choice they made.
    pub(crate) model: String,
    /// Heal new runs instead of pausing them for a person.
    pub(crate) auto: bool,
    /// Start new runs inside a live chat rather than headless.
    ///
    /// A desk-wide choice a run captures when it is queued, exactly as the
    /// thinking level is: toggling the desk afterwards must not change what an
    /// already-queued run does.
    pub(crate) as_chat: bool,
    /// The desk-wide file-access choice a new run captures.
    pub(crate) access: kaos_core::run_model::Access,
    /// Whether this run's shell actions may elevate.
    pub(crate) elevation: kaos_core::run_model::Elevation,
    pub(crate) lane: Lane,
    pub(crate) authority: Authority,
    pub(crate) authority_remembered: bool,
    /// Whether the next submitted run is detached rather than supervised here.
    ///
    /// A detached run leaves this desk entirely — no job, no stream, no pause
    /// button — because nothing here owns it once it is running. It appears in
    /// the Processes tab instead.
    pub(crate) background: bool,
    pub(crate) notice: Option<String>,
    pub(crate) output_path: String,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            runs: Vec::new(),
            last_orphan_scan: None,
            orphan_scan: None,
            restoring: None,
            mine_only: false,
            jobs: Vec::new(),
            log_reader: None,
            log_cursor: 0,
            job_cursor: 0,
            persist_cursor: 0,
            next_log_poll: None,
            next_id: 1,
            selected: None,
            input: String::new(),
            draft_source: String::new(),
            scope: Scope::Program,
            // A visual gesture must not unexpectedly spend provider tokens or
            // edit files. Live mode is one explicit toggle away.
            mode: Mode::Dry,
            think: kaos_core::config::think(),
            model: String::new(),
            // A visual gesture must not quietly become a self-restarting job.
            auto: false,
            as_chat: false,
            access: kaos_core::run_model::Access::default(),
            elevation: kaos_core::run_model::Elevation::default(),
            lane: Lane::Serial,
            authority: Authority::Ask,
            authority_remembered: false,
            background: false,
            notice: None,
            output_path: String::new(),
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        for job in self.jobs.drain(..) {
            job.kill();
        }
        for run in &self.runs {
            // A detached run owns its inlet after this window closes. Removing
            // it here made the surviving process impossible to answer/resume.
            // Attached jobs are dead after the loop above and their inlet is
            // temporary, so only those are cleaned up on desk shutdown.
            let disposable_inlet = run
                .detached
                .is_none()
                .then_some(run.inlet_path.as_ref())
                .flatten();
            for path in [
                run.temp_source.as_ref(),
                disposable_inlet,
                run.nest_path.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// The directory a program's imports resolve against, given the file its
/// buffer came from.
///
/// A desk always hands `kaos rebis run` the buffer's TEXT or a snapshot of it
/// written to the temp dir, never the file itself, so the child has nothing to
/// infer a root from. This is what it is told instead. `None` for a buffer that
/// was never opened from a file, which has no root of its own.
fn program_root(source_path: Option<&Path>) -> Option<PathBuf> {
    let parent = source_path?.parent()?;
    // `Path::parent` of a bare `main.rebis` is the EMPTY path. It means the
    // working directory, so say that.
    if parent.as_os_str().is_empty() {
        Some(PathBuf::from("."))
    } else {
        Some(parent.to_path_buf())
    }
}

impl Desk {
    /// Copy the visible run state for a detached viewport.
    ///
    /// Child processes stay owned by the main editor; duplicating a `Job` would
    /// either be impossible or give two frontends authority over one process.
    /// The detached Runs tab still opens with the retained history and controls
    /// as they stood when it was pulled out, while new work launched there gets
    /// its own local desk.
    pub(crate) fn snapshot(&self) -> Self {
        let mut runs = self.runs.clone();
        for run in &mut runs {
            // These sidecars belong to the live child in the main desk. A
            // snapshot must not remove them when its temporary desk drops.
            run.temp_source = None;
            run.inlet_path = None;
            run.nest_path = None;
        }
        Self {
            runs,
            last_orphan_scan: self.last_orphan_scan,
            orphan_scan: None,
            restoring: None,
            mine_only: self.mine_only,
            jobs: Vec::new(),
            log_reader: None,
            log_cursor: 0,
            job_cursor: 0,
            persist_cursor: 0,
            next_log_poll: None,
            next_id: self.next_id,
            selected: self.selected,
            input: self.input.clone(),
            draft_source: self.draft_source.clone(),
            scope: self.scope,
            mode: self.mode,
            think: self.think,
            model: self.model.clone(),
            auto: self.auto,
            as_chat: self.as_chat,
            access: self.access,
            elevation: self.elevation,
            lane: self.lane,
            authority: self.authority,
            authority_remembered: self.authority_remembered,
            background: self.background,
            notice: self.notice.clone(),
            output_path: self.output_path.clone(),
        }
    }

    /// The mind the next run queued from this desk will answer with.
    ///
    /// The picker's own text when there is any, and the configured binding
    /// otherwise — the empty field means "whatever Settings says", not "no
    /// model".
    pub(crate) fn chosen_model(&self) -> String {
        let chosen = self.model.trim();
        if chosen.is_empty() {
            configured_model()
        } else {
            chosen.to_string()
        }
    }

    pub(crate) fn submit(
        &mut self,
        source: String,
        lane_override: Option<Lane>,
        cwd: &Path,
        source_path: Option<PathBuf>,
    ) -> u64 {
        self.queue_under(source, lane_override, Lineage::root(), cwd, source_path)
    }

    /// Start a run detached, so it outlives this window.
    ///
    /// It keeps a row here — see [`Run::detached`] — but this desk holds no
    /// pipe to it, so its stream is read from the registry log and its control
    /// goes through the registry by pid rather than down a channel the process
    /// is not listening to.
    ///
    /// Answers the record's id, or the reason it could not be started.
    pub(crate) fn detach(
        &mut self,
        source: &str,
        cwd: &Path,
        source_path: Option<&Path>,
    ) -> Result<String, String> {
        let id = self.next_id;
        let stance = self.stance();
        let (record, inlet_path) = self.launch_detached(source, cwd, source_path, &stance, id)?;
        // Seat it like any other run. It shows as `background`, it is
        // selectable, and its row is where its state is read — the Processes
        // tab lists the registry, not your work.
        self.prune_history();
        self.next_id += 1;
        self.runs.push(Run {
            id,
            god_workspace: None,
            detached: Some(record.id.clone()),
            registry: Some(record.id.clone()),
            pid: Some(record.pid),
            inlet_path: Some(inlet_path),
            log_read: 0,
            log_finished: false,
            persisted_lines: 0,
            persisted_at: None,
            persisted_terminal: false,
            source: source.to_string(),
            source_path: source_path.map(Path::to_path_buf),
            working_dir: cwd.to_path_buf(),
            input: self.input.clone(),
            scope: self.scope,
            lane: self.lane,
            mode: stance.mode,
            think: stance.think,
            model: stance.model.clone(),
            auto: stance.auto,
            heals: 0,
            heal_at: None,
            as_chat: stance.as_chat,
            access: stance.access,
            elevation: stance.elevation,
            state: State::Running,
            output: RetainedLog::default(),
            expanded: true,
            queued_at: Instant::now(),
            held_at: Some(Instant::now()),
            working_started_at: Some(Instant::now()),
            started_at: Some(Instant::now()),
            elapsed: None,
            paused: false,
            pause_reason: None,
            paused_at: None,
            paused_total: Duration::ZERO,
            step_clock: kaos_core::run_model::StepClock::default(),
            token_ledger: kaos_core::run_model::TokenLedger::default(),
            temp_source: None,
            nest_path: None,
            input_draft: String::new(),
            lineage: Lineage::root(),
        });
        self.selected = Some(id);
        Ok(record.id)
    }

    /// The stance new work queued from this desk is launched with.
    fn stance(&self) -> Stance {
        Stance {
            mode: self.mode,
            auto: self.auto,
            think: self.think,
            model: self.chosen_model(),
            access: self.access,
            elevation: self.elevation,
            as_chat: self.as_chat,
        }
    }

    /// Start an existing row's program again, in the background, under the
    /// stance it was launched with.
    ///
    /// The background half of Resume. `start` always spawns a foreground job
    /// and clears `detached`, so a background run that had ended came back
    /// attached to this window: closing it then killed the work that had been
    /// put in the background precisely so that closing the window would not.
    /// The kind of a run is a property of the run, not of which button
    /// happened to restart it.
    ///
    /// The run keeps its id, and therefore its checkpoint journal, so this is a
    /// resume rather than a re-run: every prompt that already answered is
    /// replayed from the journal instead of being paid for again.
    ///
    /// # Errors
    ///
    /// When there is no such run, or the process could not be started.
    fn resume_detached(&mut self, id: u64, _cwd: &Path) -> Result<String, String> {
        let Some(index) = self.runs.iter().position(|run| run.id == id) else {
            return Err(format!("no run #{id}"));
        };
        let (source, source_path, working_dir, stance) = {
            let run = &self.runs[index];
            (
                run.source.clone(),
                run.source_path.clone(),
                // The registry is reaped when a process ends. Keep the launch
                // directory on the row itself so a later resume still has it.
                run.working_dir.clone(),
                Stance {
                    mode: run.mode,
                    auto: run.auto,
                    think: run.think,
                    model: run.model.clone(),
                    access: run.access,
                    elevation: run.elevation,
                    as_chat: run.as_chat,
                },
            )
        };
        let (record, inlet_path) =
            self.launch_detached(&source, &working_dir, source_path.as_deref(), &stance, id)?;
        let run = &mut self.runs[index];
        run.detached = Some(record.id.clone());
        run.registry = Some(record.id.clone());
        run.pid = Some(record.pid);
        run.inlet_path = Some(inlet_path);
        // A fresh record means a fresh log. Reading from where the old one
        // stopped would skip the new run's opening output, or worse, seek past
        // the end of a shorter file and show nothing at all.
        run.log_read = 0;
        run.log_finished = false;
        run.state = State::Running;
        run.started_at = Some(Instant::now());
        run.elapsed = None;
        Ok(record.id)
    }

    /// Spawn one detached `kaos rebis run` for `id`, and wire up its inlet and
    /// its checkpoint journal.
    ///
    /// Shared by [`Self::detach`] and [`Self::resume_detached`] so a resumed
    /// background run is launched by the same code as a new one — the two
    /// drifting is how Resume came to mean "start this in the foreground
    /// instead".
    ///
    /// Answers the new record and the inlet path it was given.
    fn launch_detached(
        &self,
        source: &str,
        cwd: &Path,
        source_path: Option<&Path>,
        stance: &Stance,
        id: u64,
    ) -> Result<(kaos_core::processes::Record, PathBuf), String> {
        // A program carries its own settings beside itself — see
        // `settings.env`'s own header. Loaded here, into THIS process, so the
        // spawn below inherits it: the CLI path finds it because it is handed
        // the file directly, and a detached run otherwise never was, since
        // `argv` below is always the buffer's text, not a path. Without this a
        // desk could only run a program successfully from the one directory
        // that happens to double as `<cwd>/modules` for it — which is the
        // fallback the resolver was never meant to be run on.
        if let Some(path) = source_path {
            if let Err(error) = kaos_core::config::load_beside(path) {
                eprintln!("kaos: could not read program settings: {error}");
            }
        }
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kaos"));
        let mut argv = vec![
            "rebis".to_string(),
            "run".to_string(),
            "--allow-tools".to_string(),
        ];
        // A program with a config.rebis runs the way the file says; the desk's
        // stance would arrive as flags the child must treat as typed, and win.
        // See `kaos_core::config::governed_by_program_config`.
        let configured =
            kaos_core::config::governed_by_program_config(program_root(source_path).as_deref());
        if !configured && matches!(stance.mode, Mode::Chaos) {
            argv.push("--chaos".to_string());
        }
        if !configured && stance.auto {
            argv.push("--auto".to_string());
        }
        if !configured && stance.as_chat {
            argv.push("--chat".to_string());
        }
        // The level, not a bare switch: `--think=low` is what leaves room for
        // the answer, and a run set to a level has to be able to say which.
        if !configured && stance.think.enabled() {
            argv.push(format!("--think={}", stance.think.label()));
        }
        // And the module root, for the same reason and from the same place.
        // Settings were only half of what living beside the file bought: the
        // other half is that `(# loki/tools)` means `loki/tools.rebis` NEXT TO
        // the program, and `argv` below is the buffer's text. Without this the
        // fetched `std/` modules still resolve and the program's own do not,
        // which surfaces as a list of undefined macros rather than as a path
        // problem.
        if let Some(root) = program_root(source_path) {
            argv.push(format!("--program-root={}", root.display()));
        }
        argv.push(source.to_string());
        // A background run must be able to STOP for input, exactly as an
        // attached one does. Without these it could not: no inlet meant the
        // ask had nowhere to be delivered, and no pause meant the child could
        // not block waiting for it — so `(&)` declined and the program carried
        // on without the value. rebis-money's mandate is that shape, which is
        // how a run in the background reached the trading loop having never
        // been told whether it was allowed to trade.
        //
        // The path itself is only unique-per-launch — it names this window and
        // this desk row, neither of which the next window has. What survives is
        // the RECORD of it: `set_control` below files this path in the registry
        // under the process's own id, so `adopt` re-attaches a later window to
        // the right inlet and `kaos processes input` can find it from a shell.
        // Without that filing, a background run could be started and then never
        // answered again once the window that started it had closed — which is
        // the whole point of a detached run.
        let inlet_path =
            std::env::temp_dir().join(format!("kaos-detached-inlet-{}-{id}", std::process::id(),));
        let _ = std::fs::remove_file(&inlet_path);
        // Reserved ahead of the spawn — this desk's row for the run does not
        // exist until after it starts, but the checkpoint path has to reach
        // the child from the first instant, so the id is claimed here instead
        // of waited for.
        //
        // Without this a detached run's journal was never wired up at all:
        // `PromptJournal::from_env` finds no path, `record`/`record_scoped`
        // become silent no-ops, and nothing under `~/.kaos/runs/` ever
        // records a completed prompt. `toggle_pause_selected`'s "no live
        // process, start it again" branch then replays an empty journal —
        // every prior firing is repeated rather than skipped, so a detached
        // run that ran for hours and then crashed or was killed restarted
        // `main.rebis` from its very first prompt on Resume, paying for and
        // re-deciding work that was already settled. The foreground path
        // (below, in `start_rebis_run`) always had this; only `detach` did
        // not.
        let checkpoint_path = kaos_core::run_model::store::checkpoint_path(id);
        if let Some(parent) = checkpoint_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let env = [
            stance.access.env(),
            stance.elevation.env(),
            vec![
                // Stated, not inherited. A detached child took this desk's own
                // environment, so the picker's choice reached every attached run
                // and silently missed the background ones — a run ticked
                // `background` answered on whatever this window happened to be
                // launched with.
                ("KAOS_MODEL".to_string(), stance.model.clone()),
                (
                    kaos_core::chaos::ENABLE_ENV.to_string(),
                    kaos_core::chaos::export(matches!(stance.mode, Mode::Chaos)).to_string(),
                ),
                // A detached run is the case full auto is most for — nobody is
                // watching it — and the one this desk cannot heal itself, holding no
                // pipe to it. Stating the stance hands the healing to the child's
                // own restart supervisor instead.
                (
                    kaos_core::auto::ENABLE_ENV.to_string(),
                    kaos_core::auto::export(stance.auto).to_string(),
                ),
                (kaos_agent::pause::ENABLE_ENV.to_string(), "1".to_string()),
                (
                    kaos_agent::pause::PROCESS_GROUP_ENV.to_string(),
                    "1".to_string(),
                ),
                (
                    kaos_workspace::rebis_inlet::INLET_PATH_ENV.to_string(),
                    inlet_path.display().to_string(),
                ),
                (
                    kaos_workspace::rebis_checkpoint::PATH_ENV.to_string(),
                    checkpoint_path.display().to_string(),
                ),
            ],
        ]
        .concat();
        let label = source
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with(';'))
            .unwrap_or("(empty)")
            .chars()
            .take(60)
            .collect::<String>();
        let record = kaos_core::processes::spawn_detached(&exe, &argv, cwd, &label, &env)?;
        kaos_core::processes::set_control(
            &record.id,
            kaos_core::processes::INLET_CONTROL,
            &inlet_path,
        )?;
        Ok((record, inlet_path))
    }

    /// Package one run into a single portable file: its source, its prompt
    /// journal (read fresh from disk, so an export always carries whatever
    /// the process itself last committed — not a snapshot this desk may be
    /// behind on), and this row's own encoding as the host-opaque trailer.
    ///
    /// The trailer round-trips through [`Run::decode`] on import, which is
    /// what lets an imported run reappear with its output and status intact
    /// instead of as a bare, historyless source file.
    ///
    /// # Errors
    ///
    /// Returns a message when there is no such run or the file cannot be
    /// written.
    pub(crate) fn export_run(&self, id: u64, path: &Path) -> Result<(), String> {
        let run = self
            .runs
            .iter()
            .find(|run| run.id == id)
            .ok_or_else(|| format!("no run #{id}"))?;
        let journal = rebis_lang::Journal::open(kaos_core::run_model::store::checkpoint_path(id));
        let bundle = rebis_lang::Bundle {
            source: run.source.clone(),
            journal,
            trailer: run.encode().into_bytes(),
        };
        bundle.write_to(path)
    }

    /// Load a run bundle from `path` and seat it as a new row, ready to
    /// resume.
    ///
    /// The journal is written out under a freshly reserved id's own
    /// checkpoint path — never the id it may have carried on whatever
    /// machine exported it, which could already name something here. The
    /// row prefers the trailer, which (when it came from this program)
    /// restores the exact source, mode, scope and accumulated output; a
    /// trailer that is not a recognizable `Run::encode` payload — a bundle
    /// from a different host, or an empty one — falls back to a bare row
    /// built from the bundle's own source, which every bundle carries
    /// regardless of what wrote it.
    ///
    /// `detached`/`pid` are always cleared: whatever process they named
    /// cannot exist on this machine, so nothing here should try to signal it.
    /// The row is otherwise `Complete`/historyless like any restored run —
    /// see [`Run::decode`] — which is exactly what makes it immediately
    /// resumable through [`Self::toggle_pause_selected`]'s existing "no live
    /// process, start again" path.
    ///
    /// # Errors
    ///
    /// Returns a message when the file is not a bundle, or its journal
    /// cannot be written back out.
    pub(crate) fn import_run(&mut self, path: &Path) -> Result<u64, String> {
        let bundle = rebis_lang::Bundle::read_from(path)?;
        self.prune_history();
        let id = self.next_id;
        self.next_id += 1;
        let checkpoint_path = kaos_core::run_model::store::checkpoint_path(id);
        bundle.journal.save_to(&checkpoint_path)?;
        let trailer = String::from_utf8(bundle.trailer).ok();
        let mut run = trailer
            .as_deref()
            .and_then(|body| Run::decode(id, body))
            .unwrap_or_else(|| Run::from_parts(id, bundle.source.clone(), "", Vec::new()));
        run.source = bundle.source;
        run.god_workspace = None;
        run.detached = None;
        run.pid = None;
        let _ = kaos_core::run_model::store::save(id, &run.encode());
        self.runs.push(run);
        self.selected = Some(id);
        Ok(id)
    }

    /// Take a process this desk did not start into the runs list.
    ///
    /// A run started from a terminal, or before this window opened, is still
    /// one of your runs — the registry has it, and the Processes tab could
    /// point at it while the Runs tab pretended it did not exist. Adopting it
    /// gives it a row: its log fills in on the next poll, and stopping it goes
    /// through the registry exactly as for one started here.
    ///
    /// The source is the argv, because that is what the registry keeps. The
    /// program text lives with whoever launched it.
    pub(crate) fn adopt(&mut self, record: &kaos_core::processes::Record) -> u64 {
        // A row this desk is already streaming from a pipe owns this record;
        // `registry` is how it says so. Matched FIRST and separately from the
        // detached shapes below, because the answer for it is different: there
        // is nothing to reconnect and nothing to re-derive. Its state comes
        // from its job, and touching it here is what produced both of the
        // symptoms this method used to have.
        if let Some(run) = self
            .runs
            .iter_mut()
            .find(|run| run.registry.as_deref() == Some(record.id.as_str()))
        {
            run.pid = Some(record.pid);
            run.working_dir = record.cwd.clone();
            return run.id;
        }
        if let Some(index) = self.runs.iter().position(|run| {
            run.detached.as_deref() == Some(record.id.as_str())
                || (run.pid == Some(record.pid) && run.detached.is_some())
        }) {
            // A restored row may name an empty nested registry alias. Point it
            // at the canonical record and replay that record's complete log.
            let run = &mut self.runs[index];
            if run.detached.as_deref() != Some(record.id.as_str()) {
                run.detached = Some(record.id.clone());
                run.registry = Some(record.id.clone());
                run.log_read = 0;
                run.log_finished = false;
                run.output.clear();
            }
            if let Some(path) =
                kaos_core::processes::control(&record.id, kaos_core::processes::INLET_CONTROL)
            {
                run.inlet_path = Some(path);
            }
            run.pid = Some(record.pid);
            run.working_dir = record.cwd.clone();
            // Only when this row is not already following the process. This
            // runs on EVERY registry sweep — every two seconds, for the life of
            // the run — and it used to reset the lifecycle unconditionally:
            // state to `Running`, the clock to the record's age, and the pause
            // flags to false, re-deriving a pause only from a trailing pause
            // MARKER. A manual pause writes prose, not a marker, so a run
            // somebody suspended un-paused itself on the next sweep: the button
            // read "resume" for up to two seconds and then flipped back to
            // "pause" while the process stayed stopped. A `SIGSTOP`ped process
            // is still `alive()`, so this fired exactly when the run really was
            // paused.
            //
            // Reconnecting is for a row that is history — restored from disk,
            // where the file cannot prove its process survived and the registry
            // can. That is a transition, and it happens once.
            let reconnecting = run.state != State::Running;
            if record.alive() && reconnecting {
                let age = Duration::from_secs(record.age());
                run.state = State::Running;
                run.queued_at = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
                run.held_at = Some(run.queued_at);
                run.working_started_at = Some(run.queued_at);
                run.started_at = Some(run.queued_at);
                run.elapsed = None;
                run.paused = false;
                run.pause_reason = None;
                if let Some(reason) = last_pause_reason(run, record) {
                    pause_clock(run, &reason);
                }
            }
            // The operating system's own answer, asked every sweep and for
            // both shapes: a process in state `T` is suspended, whoever
            // suspended it and whether or not anything was written about it.
            // This is what makes the badge and the button agree with the
            // process even when the pause came from outside Kaos entirely — a
            // `kill -STOP` in a terminal, or another window's Pause.
            if record.alive() {
                if record.paused() {
                    pause_clock(run, "paused");
                    // A background run stopped with nobody left to continue it.
                    //
                    // `kaos_agent::pause::current_run` parks a hosted run with
                    // `kill -STOP` and waits to be continued. That is a
                    // conversation between a run and the window hosting it, and
                    // a background run's host is a window that has since been
                    // closed — so every pause except a QUESTION is now a pause
                    // nobody can answer, and the run sits in state `T`
                    // indefinitely while its row reads, accurately and
                    // uselessly, "paused". Reopening the app showed a run that
                    // had been suspended for however long the app was shut.
                    //
                    // A question is the exception and stays parked: a port wait
                    // has an answer coming, through the inlet, and continuing it
                    // would make the program carry on WITHOUT the value it
                    // stopped to ask for — the one outcome worse than waiting.
                    //
                    // Only on the reconnect, never on the two-second sweep. A
                    // pause somebody made on purpose a moment ago is a pause
                    // that has to survive the next tick.
                    if reconnecting
                        && run.detached.is_some()
                        && !awaiting_an_answer(run)
                        && kaos_core::processes::resume(&record.id).is_ok()
                    {
                        resume_clock(run);
                        run.state = State::Running;
                    }
                } else if run.pause_reason.as_deref().is_some_and(|reason| {
                    kaos_workspace::rebis_inlet::awaited_port(reason).is_none()
                }) {
                    // Running again, and not stopped on a port. A port wait is
                    // the child's own protocol and outlives a momentary `ps`
                    // disagreement, so it is never cleared from here — only by
                    // a delivery.
                    resume_clock(run);
                }
            }
            let id = run.id;
            // Older builds could persist both aliases. Once the real process
            // has been identified, discard every other row for that same pid.
            self.runs.retain(|candidate| {
                candidate.id == id
                    || candidate.detached.is_none()
                    || candidate.pid != Some(record.pid)
            });
            self.selected = Some(id);
            return id;
        }
        self.prune_history();
        let id = self.next_id;
        self.next_id += 1;
        let mut run = Run::from_parts(id, record.argv.join(" "), "", Vec::new());
        run.working_dir = record.cwd.clone();
        run.detached = Some(record.id.clone());
        run.registry = Some(record.id.clone());
        run.pid = Some(record.pid);
        run.inlet_path =
            kaos_core::processes::control(&record.id, kaos_core::processes::INLET_CONTROL);
        run.state = if record.alive() {
            State::Running
        } else {
            State::Complete
        };
        // A row seen for the first time comes straight from `from_parts`, whose
        // clock is a pinned one second — it never advances, and nothing later
        // corrects it: the sweep's reconnect branch only fires for a row that
        // is NOT already Running, and a fresh adoption is seated Running. Seed
        // the real age from the record, exactly as a reconnect does, so the
        // timer counts the process's life rather than the moment it was seen.
        if run.state == State::Running {
            let age = Duration::from_secs(record.age());
            run.queued_at = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
            run.held_at = Some(run.queued_at);
            run.working_started_at = Some(run.queued_at);
            run.started_at = Some(run.queued_at);
            run.elapsed = None;
        }
        // A run that was already suspended when this desk first saw it. Without
        // this it is seated as though it were working, and the only control
        // offered for it is Pause — on a process that is already stopped.
        if record.paused() {
            pause_clock(&mut run, "paused");
        }
        self.runs.push(run);
        self.selected = Some(id);
        id
    }

    /// Fold each background run's new output into its row.
    ///
    /// A detached child holds no pipe here, so the row was showing state and
    /// nothing else — "background" meant a run you could see was alive and
    /// could not see working. The registry log is the same output by another
    /// route; this reads the part that has arrived since last time.
    ///
    /// Also settles the row when the process ends, because nothing else will:
    /// a detached run has no job whose exit `poll` could notice.
    /// Bring back what previous sessions left behind.
    ///
    /// Called once, at startup. A restored run is a record, not a process:
    /// its output and source are read back so the work is not lost, and any
    /// row that was still `RUNNING` when the window died is settled — because
    /// this desk has no pipe to it and `drain_detached_logs` will re-establish
    /// the truth for the detached ones from the registry.
    ///
    /// `next_id` is advanced past everything restored, so a new run cannot be
    /// given an id that already names a file on disk.
    pub(crate) fn restore(&mut self) {
        self.merge_restored(read_saved_runs());
    }

    /// Restore without holding up the window: thousands of records take seconds
    /// to read, and longer on a cold disk.
    ///
    /// The next id is settled before this returns, so a run started during the
    /// read cannot take an old run's id and overwrite its record. `poll` merges
    /// the result, and leaves orphan adoption until then: adopting a live run
    /// before its saved row arrives would give it a second row.
    pub(crate) fn restore_behind(&mut self) {
        self.next_id = self.next_id.max(kaos_core::run_model::store::next_id());
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("visual-run-restore".into())
            .spawn(move || {
                let _ = sender.send(read_saved_runs());
            });
        match spawned {
            Ok(_) => self.restoring = Some(receiver),
            Err(_) => self.restore(),
        }
    }

    /// Saved runs are still on their way in.
    pub(crate) fn restoring(&self) -> bool {
        self.restoring.is_some()
    }

    fn collect_restored(&mut self) -> bool {
        let Some(reader) = &self.restoring else {
            return false;
        };
        match reader.try_recv() {
            Ok(restored) => {
                self.restoring = None;
                self.merge_restored(restored);
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.restoring = None;
                false
            }
        }
    }

    fn merge_restored(&mut self, restored: Vec<Run>) {
        let known: std::collections::HashSet<u64> = self.runs.iter().map(|run| run.id).collect();
        for run in restored {
            if !known.contains(&run.id) {
                self.next_id = self.next_id.max(run.id + 1);
                self.runs.push(run);
            }
        }
        // Oldest first, as they were made.
        self.runs.sort_by_key(|run| run.id);
    }

    /// Write every run whose record has moved. Called from `poll`, which is
    /// the one place that already runs every frame and knows what changed.
    ///
    /// Runs used to be memory only: closing the window destroyed the record of
    /// every run in it, including detached ones still going. A chat survived a
    /// restart and a run did not, though a run is the more expensive of the
    /// two to lose.
    fn persist_changed(&mut self) {
        let started = Instant::now();
        let count = self.runs.len();
        for _ in 0..count {
            let index = self.persist_cursor % count;
            self.persist_cursor = (index + 1) % count;
            let run = &mut self.runs[index];
            let written = run.output.revision();
            // Written when it settles, and periodically while it is working,
            // so a killed window loses at most the tail rather than the run.
            let settled = run.state.terminal();
            if !settled
                && (written == run.persisted_lines
                    || run
                        .persisted_at
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(1)))
            {
                continue;
            }
            if settled && run.persisted_lines == written && run.persisted_terminal {
                continue;
            }
            // Disk writes are queued; encoding is throttled and shared fairly
            // across runs so a busy desk cannot serialize every log per frame.
            kaos_core::run_model::store::save_behind(run.id, &run.encode());
            run.persisted_lines = written;
            run.persisted_terminal = settled;
            run.persisted_at = Some(Instant::now());
            if started.elapsed() >= Duration::from_millis(4) {
                break;
            }
        }
    }

    /// At most one bounded read batch is in flight. Idle streams are polled
    /// at 10 Hz; backlogs continue without waiting, fairly across all runs.
    fn drain_detached_logs(&mut self) -> bool {
        if let Some(reader) = &self.log_reader {
            match reader.try_recv() {
                Ok(batch) => {
                    self.log_reader = None;
                    return self.apply_log_batch(batch);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.log_reader = None,
            }
        }
        if self.next_log_poll.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        let requests = self.log_requests();
        if requests.is_empty() {
            return false;
        }
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        if std::thread::Builder::new()
            .name("visual-run-logs".into())
            .spawn(move || {
                let batch = requests.into_iter().map(logs::Request::read).collect();
                let _ = sender.send(batch);
            })
            .is_ok()
        {
            self.log_reader = Some(receiver);
        }
        false
    }

    fn log_requests(&mut self) -> Vec<logs::Request> {
        let mut requests = Vec::new();
        let count = self.runs.len();
        for _ in 0..count {
            let index = self.log_cursor % count;
            self.log_cursor = (index + 1) % count;
            let run = &self.runs[index];
            if !(run.log_finished && run.state.terminal()) {
                if let Some(request) = logs::Request::new(run) {
                    requests.push(request);
                }
            }
            if requests.len() == logs::BATCH {
                break;
            }
        }
        requests
    }

    fn apply_log_batch(&mut self, batch: Vec<logs::Readout>) -> bool {
        let mut changed = false;
        let backlog = batch.iter().any(|read| !read.drained);
        self.next_log_poll = if backlog || self.log_cursor != 0 {
            None
        } else {
            Some(Instant::now() + Duration::from_millis(100))
        };
        for read in batch {
            // A stop, resume, deletion or replacement while I/O was pending
            // must not be undone by a stale snapshot. Its bytes can be re-read.
            let Some(run) = self.runs.iter_mut().find(|run| read.request.matches(run)) else {
                continue;
            };
            let terminal_before_read = run.state.terminal() && !read.alive;
            let drained = read.drained;
            let fresh = String::from_utf8_lossy(&read.bytes);
            if !fresh.is_empty() {
                run.log_read += read.bytes.len() as u64;
                // What the batch ENDS on, not what it passes through.
                //
                // A marker is protocol, not output, and — this is the
                // part that was wrong — it is a record of a MOMENT, not
                // a state. This loop applied every marker it read as
                // though it were the present, which is true while
                // following a live stream one line at a time and false
                // the moment a batch is longer than that. A row
                // restored from disk has `log_read` of zero, so
                // reopening the app replayed the WHOLE log: a run that
                // had stopped for input hours ago, been answered three
                // lines later and worked ever since came back paused on
                // that answered question, because the replay walked
                // over the marker and `clear_recovered_provider_pause`
                // only ever cleared provider errors, never a port.
                //
                // Settled once, at the end, from the last thing the run
                // actually said.
                let mut ends_paused: Option<String> = None;
                let mut said_anything = false;
                for line in fresh.lines() {
                    run.step_clock.observe(line);
                    run.token_ledger.observe(line);
                    match kaos_agent::pause::marker_reason(line) {
                        Some(reason) => ends_paused = Some(reason.to_string()),
                        // Output. A stopped process cannot write, so
                        // anything at all here is proof the run was
                        // continued — including past a port wait, which
                        // is answered by a delivery this very line may
                        // be reporting.
                        None => {
                            ends_paused = None;
                            said_anything = true;
                            clear_recovered_provider_pause(run);
                        }
                    }
                    // The marker is kept as it arrived. It was replaced
                    // with a readable line here, which meant the
                    // protocol was gone before any view could choose to
                    // show it — a raw toggle cannot un-destroy what
                    // ingest threw away. The reader translates it now.
                    run.output.push(line.to_string());
                }
                match ends_paused {
                    // Stopped, and nothing said since: this is now.
                    // `pause_reason` is what `awaiting_port` reads to
                    // offer the input field.
                    Some(reason) => pause_clock(run, &reason),
                    None if said_anything && run.paused => resume_clock(run),
                    None => {}
                }
                changed = true;
            }
            // The registry is the only thing that knows a detached process
            // ended — and the only thing that can stop knowing. Reaping or
            // forgetting a record removes it outright, and a row that only
            // settled on "found, and not alive" stayed RUNNING forever once
            // its record was gone, with its log deleted underneath it. The
            // two views own different things: the registry owns processes,
            // this list owns your runs, and neither should leave the other
            // holding a corpse.
            // A paused run is not a finished one. It has been SIGSTOPped, so
            // it is still alive and still resumable — settling it here would
            // take the resume button away from a run that is only waiting, and
            // a run stopped for input is exactly the case that matters.
            if !run.state.terminal() && !run.paused {
                // The outcome may be in a later slice. Do not settle/heal a
                // dead process until its stream has been completely consumed.
                let settled = !read.alive && drained;
                if settled {
                    // Whether the work is over or the process merely died is
                    // not a question the registry can answer — a detached run
                    // is never waited for, so it has no observable exit code.
                    // Its own stream is the evidence: `kaos rebis run` prints
                    // an `OUTCOME` block on the way out, and a run that reached
                    // it finished, however it finished. One that did not was
                    // killed, crashed, or was cut off.
                    let finished_properly = run
                        .output
                        .iter()
                        .rev()
                        .take(FINAL_LINES)
                        .any(|line| line.starts_with("outcome "));
                    finish_clock(run);
                    // Under full auto a background run that DIED is healed here,
                    // by the only thing that can: the child's own
                    // `restart_in_place` supervisor never runs, because the
                    // process it would have re-exec'd is gone. Without this the
                    // stance stopped at exactly the case it exists for — nobody
                    // watching, and the run is the expensive kind to lose.
                    if !finished_properly && run.auto && kaos_core::auto::may_heal_again(run.heals)
                    {
                        run.heals += 1;
                        let wait = kaos_core::auto::backoff(run.heals);
                        run.heal_at = Some(Instant::now() + wait);
                        run.paused = true;
                        run.pause_reason = Some("background process ended".to_string());
                        run.paused_at = Some(Instant::now());
                        run.output.push(format!(
                            "healing     background process ended without finishing \u{00b7} retry {}/{} in {}s",
                            run.heals,
                            kaos_core::auto::budget_label(),
                            wait.as_secs()
                        ));
                    } else {
                        run.state = State::Complete;
                    }
                    changed = true;
                }
            }
            // A process can finish after this read. Drain again next frame
            // before retiring the stream, to retain its final racing write.
            run.log_finished = terminal_before_read && drained;
        }
        changed
    }

    /// Open every run the children have asked for, beneath whichever asked.
    ///
    /// Drained on each poll rather than at completion, so a program that opens
    /// a run early is not left invisible until it finishes. The request comes
    /// through a per-run sidecar rather than the output stream: these programs
    /// are often *about* writing Rebis, and a marker in their output would let
    /// a program open runs by describing one.
    fn open_requested_runs(&mut self, _cwd: &Path) -> bool {
        let asked = self
            .runs
            .iter()
            .filter_map(|run| {
                let path = run.nest_path.as_ref()?;
                let requests = kaos_core::nest::drain(path);
                (!requests.is_empty()).then_some((
                    run.id,
                    run.lineage,
                    run.think,
                    run.working_dir.clone(),
                    requests,
                ))
            })
            .collect::<Vec<_>>();
        let mut opened = false;
        for (parent, lineage, think, working_dir, requests) in asked {
            for request in requests {
                let child = self.queue_under_with_think(
                    request.source.clone(),
                    None,
                    kaos_core::run_model::Lineage::under(parent, lineage),
                    think,
                    &working_dir,
                    None,
                );
                if let Some(run) = self.runs.iter_mut().find(|run| run.id == parent) {
                    run.output.push(format!(
                        "nested      \u{2325} run #{child} \u{2014} {}",
                        kaos_core::nest::label(&request, parent)
                    ));
                }
                opened = true;
            }
        }
        opened
    }

    /// Queue a run at a given place in the tree.
    ///
    /// [`Self::submit`] is this with a root lineage. A run an agent asked for
    /// comes through here with the asking run's lineage extended by one.
    pub(crate) fn queue_under(
        &mut self,
        source: String,
        lane_override: Option<Lane>,
        lineage: Lineage,
        cwd: &Path,
        source_path: Option<PathBuf>,
    ) -> u64 {
        let think = self.think;
        self.queue_under_with_think(source, lane_override, lineage, think, cwd, source_path)
    }

    fn queue_under_with_think(
        &mut self,
        source: String,
        lane_override: Option<Lane>,
        lineage: Lineage,
        think: Think,
        cwd: &Path,
        source_path: Option<PathBuf>,
    ) -> u64 {
        let god_workspace = lineage.parent.and_then(|id| {
            self.runs
                .iter()
                .find(|run| run.id == id)?
                .god_workspace
                .clone()
        });
        self.prune_history();
        self.draft_source.clone_from(&source);
        let id = self.next_id;
        self.next_id += 1;
        let lane = lane_override.unwrap_or(self.lane);
        // An auto run does not stop to be authorised. Ticking full auto IS the
        // authorisation — the same argument the run modal already makes for
        // choosing a live mode — and a stance whose whole promise is "it will
        // not stop" that parked its first run behind a prompt would be a stance
        // that does nothing.
        let needs_permission = self.mode.live()
            && !self.auto
            && !self.authority_remembered
            && self.authority == Authority::Ask;
        let state = if needs_permission {
            State::AwaitingPermission
        } else {
            State::Queued
        };
        self.runs.push(Run {
            id,
            god_workspace,
            detached: None,
            registry: None,
            pid: None,
            log_read: 0,
            log_finished: false,
            persisted_lines: 0,
            persisted_at: None,
            persisted_terminal: false,
            source,
            source_path,
            working_dir: cwd.to_path_buf(),
            // The desk's current choices, captured with the run so a toggle
            // afterwards does not change what an already-queued run does.
            as_chat: self.as_chat,
            access: self.access,
            elevation: self.elevation,
            input: self.input.clone(),
            scope: self.scope,
            lane,
            mode: self.mode,
            think,
            model: self.chosen_model(),
            auto: self.auto,
            heals: 0,
            heal_at: None,
            state,
            output: RetainedLog::default(),
            expanded: true,
            queued_at: Instant::now(),
            held_at: None,
            working_started_at: None,
            started_at: None,
            elapsed: None,
            paused: false,
            pause_reason: None,
            paused_at: None,
            paused_total: Duration::ZERO,
            step_clock: kaos_core::run_model::StepClock::default(),
            token_ledger: kaos_core::run_model::TokenLedger::default(),
            temp_source: None,
            inlet_path: None,
            nest_path: None,
            input_draft: String::new(),
            lineage,
        });
        self.selected = Some(id);
        if needs_permission {
            self.notice = Some(format!(
                "run #{id} needs authority before a live model can work"
            ));
        } else {
            self.start_ready_in(cwd);
        }
        id
    }

    pub(crate) fn grant_selected(&mut self, authority: Authority, cwd: &Path) {
        let Some(id) = self.selected else {
            return;
        };
        let Some(run) = self.runs.iter_mut().find(|run| run.id == id) else {
            return;
        };
        if run.state != State::AwaitingPermission {
            return;
        }
        let remember = authority == Authority::Session;
        if remember {
            self.authority_remembered = true;
            self.authority = Authority::Session;
        } else {
            self.authority = Authority::Once;
        }
        run.output.push(if remember {
            "permission  granted · remembered for this visual session".to_string()
        } else {
            "permission  granted once".to_string()
        });
        run.state = State::Queued;
        self.start_ready_in(cwd);
    }

    pub(crate) fn deny_selected(&mut self) {
        let Some(run) = self.selected_run_mut() else {
            return;
        };
        if run.state == State::AwaitingPermission {
            run.state = State::Cancelled;
            run.elapsed = Some(run.queued_at.elapsed());
            run.output.push("permission  denied".to_string());
        }
    }

    /// Start all ready parallel runs and at most one serial run.
    pub(crate) fn start_ready_in(&mut self, cwd: &Path) {
        // Busy means a process is actually running, not merely that a row
        // still says so. A run whose child died without `poll` seeing it exit
        // keeps `State::Running`, and counting that as busy wedged the serial
        // lane for the rest of the session: every later run queued and never
        // started, with the modal appearing and nothing happening. A run with
        // no live process cannot legitimately hold the lane.
        let live: std::collections::HashSet<u64> = self.jobs.iter().map(|job| job.id).collect();
        let serial_busy = self
            .runs
            .iter()
            .any(|run| !run.parallel() && run.state == State::Running && live.contains(&run.id));
        let mut serial_claimed = serial_busy;
        let ready = self
            .runs
            .iter()
            .filter(|run| run.state == State::Queued)
            .filter_map(|run| {
                if run.parallel() {
                    Some(run.id)
                } else if !serial_claimed {
                    serial_claimed = true;
                    Some(run.id)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        for id in ready {
            self.start(id, cwd);
        }
    }

    fn start(&mut self, id: u64, _cwd: &Path) {
        let Some(index) = self.runs.iter().position(|run| run.id == id) else {
            return;
        };
        let (source, input, mode, source_path, working_dir) = {
            let run = &self.runs[index];
            (
                run.source.clone(),
                run.input.clone(),
                run.mode,
                run.source_path.clone(),
                run.working_dir.clone(),
            )
        };
        // See `detach`'s equivalent call: the snapshot below is written to a
        // scratch path so a run in flight is decoupled from further edits, but
        // that means `settings.env` beside the REAL file is never found by
        // handing the scratch copy to `kaos rebis run` — it has no project of
        // its own to carry one. Loaded here, from the file the buffer actually
        // came from, so this process's env (and the child's, by inheritance)
        // carries it regardless.
        if let Some(source_path) = &source_path {
            if let Err(error) = kaos_core::config::load_beside(source_path) {
                eprintln!("kaos: could not read program settings: {error}");
            }
        }
        let path =
            std::env::temp_dir().join(format!("kaos-visual-run-{}-{id}.rebis", std::process::id()));
        if let Err(error) = std::fs::write(&path, &source) {
            let run = &mut self.runs[index];
            run.state = State::Cancelled;
            run.output
                .push(format!("could not create source snapshot: {error}"));
            return;
        }

        let mut args = vec!["rebis".to_string(), "run".to_string()];
        match mode {
            Mode::Dry => {
                args.push("--dry".to_string());
            }
            Mode::Direct => {
                args.push("--allow-tools".to_string());
            }
            Mode::Chaos => {
                args.push("--allow-tools".to_string());
                args.push("--chaos".to_string());
            }
        }
        // Stated per run, for the same reason the level is: a desk toggled after
        // a run was queued must not change what that run asks for.
        // A config.rebis governs how this program runs; the desk's per-run
        // stance would otherwise reach the child as typed flags and outrank it.
        let configured = kaos_core::config::governed_by_program_config(Some(
            program_root(source_path.as_deref())
                .unwrap_or_else(|| working_dir.clone())
                .as_path(),
        ));
        if !configured && self.runs[index].as_chat {
            args.push("--chat".to_string());
        }
        // The child heals what it can reach — a program that ran out of
        // expansion budget mid-loop, a journal tail that answered nothing —
        // and this desk heals what only it can see: a child that died. Both,
        // because neither sees the other's failures.
        if !configured && self.runs[index].auto {
            args.push("--auto".to_string());
        }
        // Always stated, never inherited: a queued run carries the level it was
        // queued with, so a desk toggled afterwards does not retroactively change
        // what an already-queued run asks for. Unless the program's config.rebis
        // states it: then the file is the level.
        if !configured {
            args.push(match self.runs[index].think {
                Think::Off => "--no-think".to_string(),
                level => format!("--think={}", level.label()),
            });
        }
        // The snapshot above lives in the temp dir, so the root the child would
        // infer from it holds no modules at all. State the real one.
        // Unsaved programs (including God's drafts) belong to their workspace,
        // not the temporary directory holding this execution's snapshot.
        let root = program_root(source_path.as_deref()).unwrap_or_else(|| working_dir.clone());
        args.push(format!("--program-root={}", root.display()));
        args.push(path.display().to_string());
        // The child stops at an `&` port and waits to be handed a value. That
        // needs three things in its environment: permission to stop at all, the
        // file to look in, and — since it owns a process group — the knowledge
        // that stopping means stopping its descendants too, so a model call in
        // flight halts with it.
        let inlet_path =
            std::env::temp_dir().join(format!("kaos-visual-inlet-{}-{id}", std::process::id()));
        let _ = std::fs::remove_file(&inlet_path);
        // The prompt journal, so a run that is cancelled, killed or crashes can
        // be started again without paying for the model calls it already made.
        //
        // This desk had the pause protocol but no journal at all: a paused run
        // resumed because its process was still alive holding the interpreter
        // stack, and anything that actually ENDED the process lost every
        // completed prompt. Keyed to the run id and deliberately NOT deleted
        // here, so relaunching the same run replays what it already answered.
        let checkpoint_path = kaos_core::run_model::store::checkpoint_path(id);
        if let Some(parent) = checkpoint_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // The same shape for runs the child asks to open beneath itself. Only
        // given when nesting is still allowed at this depth, so the limit is
        // enforced by not handing over the channel rather than by trusting the
        // child to check.
        let nest_path = self.runs[index].lineage.may_nest().then(|| {
            let path =
                std::env::temp_dir().join(format!("kaos-visual-nest-{}-{id}", std::process::id()));
            let _ = std::fs::remove_file(&path);
            path
        });
        // Claim the child's registry identity here rather than letting it mint
        // its own. Two things follow from it, and the desk could have neither
        // without it: the registry sweep recognises this row as the owner of
        // that record instead of seating a second, streamless one for the same
        // process, and every line read off the pipe below is mirrored into that
        // record's log — so the stream survives this window closing and can be
        // read back by whatever opens next. See `kaos_core::processes::ID_ENV`.
        let registry = kaos_core::processes::reserve_id();
        let launch = Launch {
            program: kaos_executable(),
            args,
            cwd: working_dir,
            // The access choice leads, so what a run may READ is stated in the
            // same place as what it may do — and stated per run rather than
            // inherited, for the same reason the stance is: a desk launched
            // with `KAOS_LOAD_ANYWHERE` must not silently widen a run someone
            // chose `confined` for.
            env: [
                self.runs[index].access.env(),
                self.runs[index].elevation.env(),
                vec![
                    // The run's own binding, not the configuration's: the
                    // desk offers a picker, and a run that read the global
                    // setting here would ignore it — and would also change mind
                    // mid-lane if Settings was edited while it waited.
                    ("KAOS_MODEL".to_string(), self.runs[index].model.clone()),
                    (kaos_agent::pause::ENABLE_ENV.to_string(), "1".to_string()),
                    // The stance travels with the run, so a program that opens a
                    // nested run or a chat beneath itself inherits it. Written
                    // unconditionally, including "0": this editor may itself have
                    // been launched with `KAOS_CHAOS=1`, and a dry or direct run
                    // that merely inherited that would not be the run the user
                    // chose in the modal.
                    (
                        kaos_core::chaos::ENABLE_ENV.to_string(),
                        kaos_core::chaos::export(mode == Mode::Chaos).to_string(),
                    ),
                    // The stance travels with the run for the same reason the
                    // chaos one does, and is stated even when off: this editor
                    // may itself have been launched under `KAOS_AUTO=1`, and a
                    // supervised run that merely inherited that would restart
                    // itself when the person watching it expected it to stop.
                    (
                        kaos_core::auto::ENABLE_ENV.to_string(),
                        kaos_core::auto::export(self.runs[index].auto).to_string(),
                    ),
                    (
                        kaos_agent::pause::PROCESS_GROUP_ENV.to_string(),
                        "1".to_string(),
                    ),
                    (
                        kaos_workspace::rebis_inlet::INLET_PATH_ENV.to_string(),
                        inlet_path.display().to_string(),
                    ),
                    (
                        kaos_workspace::rebis_checkpoint::PATH_ENV.to_string(),
                        checkpoint_path.display().to_string(),
                    ),
                ],
            ]
            .concat()
            .into_iter()
            .chain(nest_path.iter().map(|path| {
                (
                    kaos_core::nest::NEST_PATH_ENV.to_string(),
                    path.display().to_string(),
                )
            }))
            .chain(
                registry
                    .iter()
                    .map(|id| (kaos_core::processes::ID_ENV.to_string(), id.clone())),
            )
            .collect(),
            stdin: Some(input),
            process_group: true,
        };

        match Job::spawn_logged(
            id,
            launch,
            registry.as_deref().map(kaos_core::processes::log_path),
        ) {
            Ok(job) => {
                self.jobs.push(job);
                let run = &mut self.runs[index];
                // Reattach to what was actually just started. `start` always
                // spawns a foreground job tracked in `self.jobs`, never a
                // registry process — but a row resumed from a detached run
                // still named the OLD, now-dead registry record here. Left
                // in place, `drain_detached_logs` keys off `detached` alone:
                // on the very next poll it would look that dead id up, find
                // it gone, and settle this row back to `Complete` out from
                // under the live job it is actually streaming, seconds after
                // Resume restarted it. A fresh run never had either field set,
                // so clearing them is a no-op there.
                run.detached = None;
                run.pid = None;
                // The record this run's child registers under. `detached` stays
                // clear — nothing about owning a record makes this a background
                // run — but the identity is kept so the sweep can tell that this
                // row already has the process that record names.
                run.registry = registry;
                run.log_read = 0;
                run.log_finished = false;
                run.temp_source = Some(path);
                run.inlet_path = Some(inlet_path);
                run.nest_path = nest_path;
                run.state = State::Running;
                run.started_at.get_or_insert_with(Instant::now);
                run.elapsed = None;
                run.paused = false;
                run.pause_reason = None;
                run.output.push(match mode {
                    Mode::Dry => {
                        "mode        DRY · deterministic, no provider or tools".to_string()
                    }
                    Mode::Direct => "mode        DIRECT · one tool agent per prompt".to_string(),
                    Mode::Chaos => {
                        "mode        CHAOS · Kaos tool-agent expansion enabled".to_string()
                    }
                });
                self.notice = Some(format!("run #{id} started"));
            }
            Err(error) => {
                self.fail_start(index, path, &format!("could not launch kaos: {error}"));
            }
        }
    }

    fn fail_start(&mut self, index: usize, path: PathBuf, message: &str) {
        let _ = std::fs::remove_file(path);
        let run = &mut self.runs[index];
        run.state = State::Cancelled;
        run.elapsed = Some(run.queued_at.elapsed());
        run.output.push(message.to_string());
        self.notice = Some(message.to_string());
    }

    /// Discover external runs every two seconds. Registry and process-table
    /// reads happen on a worker, with at most one scan outstanding per desk.
    fn pick_up_orphans(&mut self) -> bool {
        if let Some(scan) = &self.orphan_scan {
            match scan.try_recv() {
                Ok((dropped, records)) => {
                    self.orphan_scan = None;
                    return self.adopt_orphans(dropped, records);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.orphan_scan = None,
            }
        }
        if self
            .last_orphan_scan
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
        {
            return false;
        }
        let first = self.last_orphan_scan.is_none();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        if std::thread::Builder::new()
            .name("visual-run-registry".into())
            .spawn(move || {
                let dropped = if first {
                    kaos_core::processes::reap()
                } else {
                    0
                };
                let _ = sender.send((dropped, kaos_core::processes::running()));
            })
            .is_ok()
        {
            self.orphan_scan = Some(receiver);
            self.last_orphan_scan = Some(Instant::now());
        }
        false
    }

    fn adopt_orphans(
        &mut self,
        dropped: usize,
        records: Vec<kaos_core::processes::Record>,
    ) -> bool {
        if dropped > 0 {
            self.notice = Some(format!(
                "cleared {dropped} finished run record{}",
                if dropped == 1 { "" } else { "s" }
            ));
        }
        let mut adopted = false;
        for record in records {
            let already_present = self.runs.iter().any(|run| {
                run.detached.as_deref() == Some(record.id.as_str())
                    || run.registry.as_deref() == Some(record.id.as_str())
            });
            self.adopt(&record);
            adopted |= !already_present;
        }
        adopted
    }

    /// Record what one run's child exited with, and decide what happens next.
    ///
    /// Lifted out of `poll` because this is where the interesting decision is —
    /// complete, abstained, healed, or paused for a person — and inside a
    /// polling loop over live jobs it could only be exercised by spawning real
    /// children.
    fn settle_exit(&mut self, id: u64, code: i32) {
        let Some(run) = self.runs.iter_mut().find(|run| run.id == id) else {
            return;
        };
        finish_clock(run);
        if code == 0 {
            run.state = State::Complete;
            run.output
                .push("complete    \u{2713} run finished".to_string());
        } else if code == kaos_core::outcome::ABSTAINED_EXIT {
            // A run that abstained FINISHED. Falling into the branch below
            // would pause it as though the process had fallen over, and offer
            // to retry work that was already done and already judged —
            // reporting a sound refusal as a crash, which is the confusion the
            // separate exit code exists to prevent. Full auto does not heal it
            // either: see `kaos_core::auto::heals`.
            run.state = State::Abstained;
            run.output
                .push("abstained   \u{2298} the work is done and the gate refused it".to_string());
        } else {
            // Match terminal recovery semantics: a non-success exit is
            // inspectable and resumable rather than silently becoming a
            // terminal "failed" state.
            run.state = State::Running;
            run.paused = true;
            run.pause_reason = Some(format!("process exited {code}"));
            run.paused_at = Some(Instant::now());
            // Under full auto this pause is where the healing happens: the row
            // still says why it stopped, and a heal is booked rather than
            // waiting for somebody to press Resume. That wait is correct when a
            // person is watching and is the whole failure overnight — a run
            // that fell over at 2am and did nothing until morning.
            let budget = kaos_core::auto::budget_label();
            if run.auto
                && kaos_core::auto::heals(code)
                && kaos_core::auto::may_heal_again(run.heals)
            {
                run.heals += 1;
                let wait = kaos_core::auto::backoff(run.heals);
                run.heal_at = Some(Instant::now() + wait);
                run.output.push(format!(
                    "healing     process exited {code} \u{00b7} retry {}/{budget} in {}s",
                    run.heals,
                    wait.as_secs()
                ));
            } else {
                run.output.push(format!(
                    "paused      process exited {code} \u{00b7} Resume retries from the captured source"
                ));
                if run.auto && kaos_core::auto::heals(code) {
                    // Said plainly. A stance that gave up quietly would be
                    // indistinguishable, in the morning, from one that was
                    // never on. Only reachable now when a budget was set on
                    // purpose — the default does not stop.
                    run.output.push(format!(
                        "auto        heal budget spent after {} attempt(s) \u{00b7} left paused for you",
                        run.heals
                    ));
                }
            }
        }
        if let Some(path) = run.inlet_path.take() {
            let _ = std::fs::remove_file(path);
        }
        if let Some(path) = run.temp_source.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Start any run whose booked heal has come due.
    ///
    /// Separate from the booking, and time-based rather than immediate, because
    /// a failure that will clear does not clear instantly: relaunching the
    /// moment a child dies is how a provider outage becomes a thousand runs a
    /// minute. The wait climbs the sequence; see [`kaos_core::auto::backoff`].
    fn settle_heals(&mut self, cwd: &Path) -> bool {
        let now = Instant::now();
        let due: Vec<u64> = self
            .runs
            .iter()
            .filter(|run| run.heal_at.is_some_and(|at| at <= now))
            .map(|run| run.id)
            .collect();
        if due.is_empty() {
            return false;
        }
        for id in due {
            let Some(index) = self.runs.iter().position(|run| run.id == id) else {
                continue;
            };
            // A background run heals in the background. Below, `start_ready_in`
            // spawns a foreground job and clears `detached` — so an unattended
            // overnight heal would quietly re-parent the work to a window that
            // may not be open by morning, which is the one thing a detached run
            // was chosen to avoid.
            if self.runs[index].detached.is_some() {
                let dropped = kaos_workspace::rebis_checkpoint::PromptJournal::at(
                    kaos_core::run_model::store::checkpoint_path(id),
                )
                .discard_unanswered_tail();
                let attempt = self.runs[index].heals;
                if let Some(run) = self.runs.get_mut(index) {
                    run.heal_at = None;
                    resume_clock(run);
                    run.output.push(match dropped {
                        0 => format!(
                            "healing     \u{25b6} retry {attempt} \u{00b7} background \u{00b7} continuing from the journal"
                        ),
                        n => format!(
                            "healing     \u{25b6} retry {attempt} \u{00b7} background \u{00b7} dropped {n} step(s) that answered nothing"
                        ),
                    });
                }
                if let Err(error) = self.resume_detached(id, cwd) {
                    if let Some(run) = self.runs.get_mut(index) {
                        pause_clock(run, "background heal failed");
                        run.output.push(format!("paused      {error}"));
                    }
                }
                continue;
            }
            // The same drop the Resume button makes, and for the same reason: a
            // journaled prompt that answered NOTHING replays as that nothing,
            // so a heal that kept it would re-enact the failure it is healing
            // on every attempt.
            let dropped = kaos_workspace::rebis_checkpoint::PromptJournal::at(
                kaos_core::run_model::store::checkpoint_path(id),
            )
            .discard_unanswered_tail();
            let run = &mut self.runs[index];
            run.heal_at = None;
            resume_clock(run);
            run.state = State::Queued;
            run.output.push(match dropped {
                0 => format!(
                    "healing     ▶ retry {} · continuing from the journal",
                    run.heals
                ),
                n => format!(
                    "healing     ▶ retry {} · dropped {n} step(s) that answered nothing",
                    run.heals
                ),
            });
        }
        self.start_ready_in(cwd);
        true
    }

    pub(crate) fn poll(&mut self, cwd: &Path) -> bool {
        let mut changed = self.collect_restored();
        if self.restoring.is_none() {
            changed |= self.pick_up_orphans();
        }
        changed |= self.open_requested_runs(cwd);
        changed |= self.drain_detached_logs();
        self.persist_changed();
        let mut finished = Vec::new();
        let started = Instant::now();
        let count = self.jobs.len();
        for _ in 0..count {
            let index = self.job_cursor % count;
            self.job_cursor = (index + 1) % count;
            let job = &self.jobs[index];
            for event in job.drain_limit(64, 64 * 1024) {
                match event {
                    Event::Line(line) => {
                        if let Some(run) = self.runs.iter_mut().find(|run| run.id == job.id) {
                            // The pipe reader already mirrored this line off
                            // the UI thread; track its offset without disk I/O.
                            if run.registry.is_some() {
                                run.log_read += line.len() as u64 + 1;
                            }
                            run.step_clock.observe(&line);
                            run.token_ledger.observe(&line);
                            // The child announces a stop on a private marker
                            // line, then suspends itself. Consume the marker —
                            // it is protocol, not output — and record the stop,
                            // so the pane can tell a run waiting for the reader
                            // from one that is simply working.
                            match kaos_agent::pause::marker_reason(&line) {
                                Some(reason) => {
                                    pause_clock(run, reason);
                                    // Kept as it arrived, like the detached
                                    // path: the reader translates protocol,
                                    // ingest does not delete it.
                                    run.output.push(line);
                                }
                                None => {
                                    clear_recovered_provider_pause(run);
                                    run.output.push(line);
                                }
                            }
                            changed = true;
                        }
                    }
                    Event::Done(code) => {
                        finished.push((job.id, code));
                        changed = true;
                        break;
                    }
                }
            }
            if started.elapsed() >= Duration::from_millis(4) {
                break;
            }
        }
        changed |= self.settle_heals(cwd);
        finished.sort_unstable();
        finished.dedup();
        for (id, code) in finished {
            self.jobs.retain(|job| job.id != id);
            self.settle_exit(id, code);
        }
        if changed {
            self.start_ready_in(cwd);
        }
        changed
    }

    /// Hand `value` to the `&` port run `id` is stopped on, and let it continue.
    ///
    /// Delivery is a file the child re-reads when it wakes, so the value must be
    /// in place BEFORE the resume signal — a child resumed with nothing waiting
    /// parks itself again, and the reader would see nothing happen. Returns
    /// whether the run was actually waiting and the value was delivered.
    /// The run stopped at a fork, and the two doors it is offering.
    ///
    /// The lowest id, so a session with several parallel runs asks its
    /// questions in the order they were started rather than in whatever order
    /// the poll happened to see them. Read fresh every frame rather than cached
    /// in the pane: a fork answered in one window must stop being a question in
    /// every other, and the run list is the one place that knows.
    pub(crate) fn pending_fork(&self) -> Option<(u64, kaos_core::binary::Fork)> {
        self.runs
            .iter()
            .filter_map(|run| Some((run.id, run.awaiting_fork()?)))
            .min_by_key(|(id, _)| *id)
    }

    /// Open one of a fork's doors: deliver its token and resume the run.
    ///
    /// Delivery is [`Self::deliver_input`] — a fork's port is an ordinary port
    /// and its token an ordinary value, so nothing about the transport differs.
    /// What this adds is the record: a lazy `%` never expands the branch that
    /// was not taken, so unless the door not opened is named here, nothing
    /// downstream will ever show that there was a choice.
    pub(crate) fn open_door(&mut self, id: u64, left: bool) -> bool {
        let Some(fork) = self
            .runs
            .iter()
            .find(|run| run.id == id)
            .and_then(Run::awaiting_fork)
        else {
            self.notice = Some(format!("run #{id} is not waiting at a fork"));
            return false;
        };
        if !self.deliver_input(id, kaos_core::binary::Fork::token(left)) {
            return false;
        }
        if let Some(run) = self.runs.iter_mut().find(|run| run.id == id) {
            run.output.push(format!(
                "door        → {} · not {}",
                fork.caption(left),
                fork.caption(!left)
            ));
        }
        true
    }

    pub(crate) fn deliver_input(&mut self, id: u64, value: &str) -> bool {
        let Some(index) = self.runs.iter().position(|run| run.id == id) else {
            return false;
        };
        let Some(port) = self.runs[index].awaiting_port().map(str::to_string) else {
            self.notice = Some(format!("run #{id} is not waiting for input"));
            return false;
        };
        let Some(path) = self.runs[index].inlet_path.clone() else {
            self.notice = Some(format!("run #{id} has no input seam"));
            return false;
        };
        if let Err(error) = kaos_workspace::rebis_inlet::deliver(&path, &port, value) {
            self.notice = Some(format!("could not deliver input to run #{id}: {error}"));
            return false;
        }
        // Only now wake it. A background run has no job here, so the wake
        // goes through the registry — without this the value was written to
        // the inlet and the child stayed stopped, which looks exactly like the
        // answer being ignored.
        if let Some(process) = self.runs[index].detached.clone() {
            if let Err(error) = kaos_core::processes::resume(&process) {
                self.notice = Some(format!("delivered, but could not resume: {error}"));
                return false;
            }
        } else if let Some(job) = self.jobs.iter().find(|job| job.id == id) {
            if !job.signal("-CONT") {
                self.notice = Some(format!("delivered, but could not resume run #{id}"));
                return false;
            }
        }
        let run = &mut self.runs[index];
        resume_clock(run);
        run.input_draft.clear();
        run.output
            .push(format!("received    ⌷ {port} ← {}", one_line(value)));
        true
    }

    pub(crate) fn toggle_pause_selected(&mut self, cwd: &Path) {
        let Some(id) = self.selected else {
            return;
        };
        let Some(run_index) = self.runs.iter().position(|run| run.id == id) else {
            return;
        };
        // Pausing needs a running run; RESUMING needs a paused one, and a
        // paused run that something has since marked terminal is exactly the
        // case a person is trying to rescue. Refusing both under one condition
        // meant a run that failed while stopped could never be woken.
        let paused = self.runs[run_index].paused;
        let resumable_terminal = self.runs[run_index].state.terminal();
        if !paused && !resumable_terminal && self.runs[run_index].state != State::Running {
            self.notice = Some("this run is queued and has not started yet".to_string());
            return;
        }
        let resume = paused || resumable_terminal;
        // A background run holds no job here, but it is still suspendable: the
        // registry knows its pid, and SIGSTOP does not care who is listening.
        // Routing through it is what lets one pause control serve both kinds.
        // Whether the signal went to a detached process or to a child job, the
        // BOOKKEEPING afterwards is the same — and it used to happen in only
        // one of the two branches. A detached run was signalled and then
        // returned from, so `run.paused` stayed false: the button appeared to
        // do nothing, the clock kept running, and the next press sent `-STOP`
        // to an already-stopped process instead of `-CONT`. The run was then
        // suspended with no way back, which is how one sat in state `T` for
        // five hours while the panel showed it live.
        //
        // `detached` names a registry record, not a live process — it is set
        // once and never cleared, so it still names a record after the run it
        // pointed at has exited. Resume then reached `processes::resume`,
        // which refuses anything not in the OS process table with
        // `"{id} is not running"`; that error was returned to the caller
        // instead of falling through to the restart-from-journal branch
        // below, so the button on a FINISHED detached run did nothing but
        // post that error as a notice. Only route through the registry
        // signal when its record is still alive; a detached-but-ended run
        // now falls through exactly as a job-less foreground run does.
        let live_detached = self.runs[run_index].detached.clone().filter(|process| {
            kaos_core::processes::get(process).is_some_and(|record| record.alive())
        });
        let signalled = if let Some(process) = live_detached {
            let outcome = if resume {
                kaos_core::processes::resume(&process)
            } else {
                kaos_core::processes::pause(&process)
            };
            match outcome {
                Ok(()) => true,
                Err(error) => {
                    self.notice = Some(error);
                    return;
                }
            }
        } else if let Some(job) = self.jobs.iter().find(|job| job.id == id) {
            let signal = if resume { "-CONT" } else { "-STOP" };
            if !job.signal(signal) {
                self.notice = Some(format!("could not send {signal} to run #{id}"));
                return;
            }
            true
        } else {
            false
        };
        if signalled {
            let run = &mut self.runs[run_index];
            if resume {
                resume_clock(run);
                run.output.push("resumed     ▶ run continues".to_string());
            } else {
                pause_clock(run, "paused manually");
                run.output.push("paused      ⏸ run suspended".to_string());
            }
        } else if resume {
            // No live process: this run ended, and Resume means START IT AGAIN.
            // The journal replays every prompt that answered, so the restart is
            // cheap — but a prompt that answered NOTHING is journaled too, and
            // replaying that is how Resume used to re-enact the failure instead
            // of recovering from it. The same step, the same nothing, the same
            // pause, on every press.
            //
            // Pressing the button is an explicit request to retry, so the
            // unanswered tail is dropped here rather than by weakening replay
            // for every other caller — a resume after a kill or a spent
            // expansion budget still continues exactly.
            let dropped = kaos_workspace::rebis_checkpoint::PromptJournal::at(
                kaos_core::run_model::store::checkpoint_path(id),
            )
            .discard_unanswered_tail();
            let run = &mut self.runs[run_index];
            let model_changed = false;
            // A run that was in the background goes back to the background.
            // Below this, `start_ready_in` spawns a foreground job and clears
            // `detached`, so Resume used to quietly convert a background run
            // into one owned by this window — and closing the window then killed
            // work that had been detached precisely so that closing the window
            // would not. Being a background run is a property of the run.
            if run.detached.is_some() {
                resume_clock(run);
                let announced = match (dropped, model_changed) {
                    (0, false) => "resumed     \u{25b6} background \u{00b7} retrying captured source".to_string(),
                    (0, true) => format!(
                        "resumed     \u{25b6} background \u{00b7} retrying captured source \u{00b7} now on {}",
                        run.model
                    ),
                    (n, false) => format!(
                        "resumed     \u{25b6} background \u{00b7} retrying {n} step(s) that answered nothing"
                    ),
                    (n, true) => format!(
                        "resumed     \u{25b6} background \u{00b7} retrying {n} step(s) that answered nothing \u{00b7} now on {}",
                        run.model
                    ),
                };
                run.output.push(announced);
                match self.resume_detached(id, cwd) {
                    Ok(process) => {
                        self.notice =
                            Some(format!("run #{id} resumed in the background as {process}"));
                    }
                    Err(error) => {
                        self.notice = Some(format!("could not resume run #{id}: {error}"));
                        if let Some(run) = self.runs.iter_mut().find(|run| run.id == id) {
                            pause_clock(run, "background resume failed");
                            run.output.push(format!("paused      {error}"));
                        }
                    }
                }
                return;
            }
            resume_clock(run);
            run.output.push(match (dropped, model_changed) {
                (0, false) => "resumed     ▶ retrying captured source".to_string(),
                (0, true) => format!(
                    "resumed     ▶ retrying captured source \u{00b7} now on {}",
                    run.model
                ),
                (1, false) => "resumed     ▶ retrying the step that answered nothing".to_string(),
                (1, true) => format!(
                    "resumed     ▶ retrying the step that answered nothing \u{00b7} now on {}",
                    run.model
                ),
                (n, false) => format!("resumed     ▶ retrying {n} steps that answered nothing"),
                (n, true) => format!(
                    "resumed     ▶ retrying {n} steps that answered nothing \u{00b7} now on {}",
                    run.model
                ),
            });
            run.state = State::Queued;
            self.start_ready_in(cwd);
        } else {
            self.notice = Some("this run has no live process to pause".to_string());
        }
    }

    pub(crate) fn cancel_selected(&mut self, cwd: &Path) {
        let Some(id) = self.selected else {
            return;
        };
        if let Some(job) = self.jobs.iter().find(|job| job.id == id) {
            job.kill();
        }
        self.jobs.retain(|job| job.id != id);
        // A background run holds no job here. It is still stoppable — the
        // registry knows its pid — so cancelling a row must reach the process
        // that row stands for, or the button lies.
        let detached = self
            .runs
            .iter()
            .find(|run| run.id == id)
            .and_then(|run| run.detached.clone());
        if let Some(process) = detached {
            if let Err(error) = kaos_core::processes::stop(&process) {
                if let Some(run) = self.runs.iter_mut().find(|run| run.id == id) {
                    run.output
                        .push(format!("could not stop {process}: {error}"));
                }
                return;
            }
        }
        if let Some(run) = self.runs.iter_mut().find(|run| run.id == id) {
            if run.state.terminal() {
                return;
            }
            finish_clock(run);
            run.state = State::Cancelled;
            run.paused = false;
            run.pause_reason = None;
            run.output.push("cancelled   by user".to_string());
            if let Some(path) = run.temp_source.take() {
                let _ = std::fs::remove_file(path);
            }
        }
        self.start_ready_in(cwd);
    }

    pub(crate) fn cancel_all(&mut self, cwd: &Path) {
        let active = self
            .runs
            .iter()
            .filter(|run| !run.state.terminal())
            .map(|run| run.id)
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
        let Some(index) = self.runs.iter().position(|run| run.id == id) else {
            return;
        };
        if self.runs[index].state == State::Running {
            self.notice = Some("cancel a running run before removing it".to_string());
            return;
        }
        if let Some(path) = self.runs[index].inlet_path.take() {
            let _ = std::fs::remove_file(path);
        }
        if let Some(path) = self.runs[index].temp_source.take() {
            let _ = std::fs::remove_file(path);
        }
        let _ = kaos_core::run_model::store::forget(id);
        self.runs.remove(index);
        self.selected = self
            .runs
            .get(index.min(self.runs.len().saturating_sub(1)))
            .map(|run| run.id);
    }

    pub(crate) fn selected_run(&self) -> Option<&Run> {
        let id = self.selected?;
        self.runs.iter().find(|run| run.id == id)
    }

    pub(crate) fn selected_run_mut(&mut self) -> Option<&mut Run> {
        let id = self.selected?;
        self.runs.iter_mut().find(|run| run.id == id)
    }

    fn prune_history(&mut self) {
        // One pass, not one `remove` per run: history can be thousands of rows
        // past the cap, and shifting them all for each removal stalled a frame.
        let mut excess = (self.runs.len() + 1).saturating_sub(MAX_RUN_HISTORY);
        if excess == 0 {
            return;
        }
        self.runs.retain_mut(|run| {
            if excess == 0 || !run.state.terminal() {
                return true;
            }
            excess -= 1;
            for path in [run.temp_source.take(), run.inlet_path.take()]
                .into_iter()
                .flatten()
            {
                let _ = std::fs::remove_file(path);
            }
            false
        });
    }

    pub(crate) fn has_live_process(&self, id: u64) -> bool {
        self.jobs.iter().any(|job| job.id == id)
    }

    /// Whether resuming this run would START IT AGAIN rather than continue the
    /// process it already has.
    ///
    /// The distinction the Resume button needs in order to know whether it has
    /// anything to ask. Continuing is a `SIGCONT` to a process that is mid-call
    /// and holding its whole interpreter stack — there is nothing to configure
    /// and no honest way to change its mind. Restarting is a fresh launch, and
    /// every choice about it is open again; that one goes through the modal.
    ///
    /// Mirrors [`Self::toggle_pause_selected`]'s own branch exactly: a live job
    /// here, or a detached record the operating system still has.
    #[must_use]
    pub(crate) fn resume_restarts(&self, id: u64) -> bool {
        if self.has_live_process(id) {
            return false;
        }
        let Some(run) = self.runs.iter().find(|run| run.id == id) else {
            return false;
        };
        !run.detached.as_deref().is_some_and(|process| {
            kaos_core::processes::get(process).is_some_and(|record| record.alive())
        })
    }

    pub(crate) fn polling(&self) -> bool {
        self.restoring.is_some()
            || self.log_reader.is_some()
            || self.orphan_scan.is_some()
            || self
                .runs
                .iter()
                .any(|run| run.detached.is_some() && !run.log_finished)
    }

    pub(crate) fn has_active(&self) -> bool {
        self.runs.iter().any(|run| {
            matches!(
                run.state,
                State::AwaitingPermission | State::Queued | State::Running
            )
        })
    }

    pub(crate) fn active_count(&self) -> usize {
        self.runs
            .iter()
            .filter(|run| {
                matches!(
                    run.state,
                    State::AwaitingPermission | State::Queued | State::Running
                )
            })
            .count()
    }

    pub(crate) fn selected_output(&self) -> String {
        self.selected_run()
            .map(|run| run.output.join("\n"))
            .unwrap_or_default()
    }

    pub(crate) fn write_selected_output(&mut self, cwd: &Path) {
        let path = self.output_path.trim();
        if path.is_empty() {
            self.notice = Some("choose an output path first".to_string());
            return;
        }
        let target = if Path::new(path).is_absolute() {
            PathBuf::from(path)
        } else {
            cwd.join(path)
        };
        let output = self.selected_output();
        self.notice = Some(match std::fs::write(&target, output) {
            Ok(()) => format!("wrote {}", target.display()),
            Err(error) => format!("could not write {}: {error}", target.display()),
        });
    }
}

fn finish_clock(run: &mut Run) {
    run.elapsed = Some(run.elapsed());
    run.paused_at = None;
}

/// A delivered value collapsed to one readable line for the run's trace. The
/// value itself already reached the child; this is only the record of it.
fn one_line(value: &str) -> String {
    let flat = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > 60 {
        format!("{}…", flat.chars().take(60).collect::<String>())
    } else {
        flat
    }
}

/// How much of a run's log to read back looking for why it stopped.
///
/// The marker is written immediately before the stop, so it is the last thing
/// a parked run said — but a run can print after being continued and park
/// again, so this reads a window rather than one line.
const PAUSE_SCAN_LINES: usize = 40;

/// Why the run last said it was pausing.
///
/// From the registry LOG first, because that is the live copy: the process goes
/// on writing it after the window that started it is gone, while this row's own
/// output stopped at the moment the window closed. Reading the stale copy is
/// what made a run that parked on a question come back labelled only "paused",
/// with the port it was waiting for lost — and with it the one path that could
/// have answered it.
///
/// Falls back to the row for a run with nothing in the registry to read.
fn last_pause_reason(run: &Run, record: &kaos_core::processes::Record) -> Option<String> {
    let newest_marker = |lines: &mut dyn Iterator<Item = &str>| {
        lines
            .filter(|line| !line.trim().is_empty())
            .last()
            .and_then(kaos_agent::pause::marker_reason)
            .map(str::to_string)
    };
    let log = record.tail(PAUSE_SCAN_LINES);
    newest_marker(&mut log.lines())
        .or_else(|| newest_marker(&mut run.output.iter().map(String::as_str)))
}

/// Whether this run is stopped on a question, rather than merely stopped.
///
/// The distinction the resume above turns on: a port wait has an answer coming
/// through the inlet and must be left alone; anything else, in the background,
/// is a run waiting for a window that is not there any more.
fn awaiting_an_answer(run: &Run) -> bool {
    run.pause_reason
        .as_deref()
        .is_some_and(|reason| kaos_workspace::rebis_inlet::awaited_port(reason).is_some())
}

fn pause_clock(run: &mut Run, reason: &str) {
    if run.paused {
        return;
    }
    run.paused = true;
    run.pause_reason = Some(reason.to_string());
    run.paused_at = Some(Instant::now());
}

fn resume_clock(run: &mut Run) {
    if let Some(paused_at) = run.paused_at.take() {
        run.paused_total += paused_at.elapsed();
    }
    run.paused = false;
    run.pause_reason = None;
    run.elapsed = None;
}

/// Output after a transient pause is proof that the self-resume fired. Both
/// detached and job-backed ingestion call this so neither UI keeps a stale
/// PAUSED badge while the child is already working again.
fn clear_recovered_provider_pause(run: &mut Run) {
    if run.paused
        && run
            .pause_reason
            .as_deref()
            .is_some_and(kaos_agent::pause::retryable_model_error)
    {
        resume_clock(run);
        run.output
            .push("recovered   ▶ provider connection restored".to_string());
    }
}

/// Find the canonical Kaos command whether visual mode is linked into `kaos`
/// or launched from the standalone `kaos-visual` binary.
pub(crate) fn kaos_executable() -> PathBuf {
    if let Some(path) = std::env::var_os("KAOS_BIN").map(PathBuf::from) {
        return path;
    }
    if let Ok(current) = std::env::current_exe() {
        if current
            .file_stem()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == "kaos")
        {
            return current;
        }
        if let Some(sibling) = current.parent().map(|parent| parent.join("kaos")) {
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    PathBuf::from("kaos")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick_up_orphans(desk: &mut Desk) -> bool {
        let changed = desk.pick_up_orphans();
        if let Some(scan) = desk.orphan_scan.take() {
            let (dropped, records) = scan.recv_timeout(Duration::from_secs(5)).unwrap();
            return desk.adopt_orphans(dropped, records) || changed;
        }
        changed
    }

    fn drain_logs(desk: &mut Desk) -> bool {
        let batch = if let Some(reader) = desk.log_reader.take() {
            reader.recv_timeout(Duration::from_secs(5)).unwrap()
        } else {
            desk.log_requests()
                .into_iter()
                .map(logs::Request::read)
                .collect()
        };
        desk.apply_log_batch(batch)
    }

    #[test]
    fn parallel_log_batches_are_bounded_and_rotate_across_every_run() {
        let mut desk = Desk::default();
        for id in 0..40 {
            let mut run = Run::from_parts(id, "", "", Vec::new());
            run.detached = Some(format!("parallel-{id}"));
            desk.runs.push(run);
        }
        let mut seen = Vec::new();
        for _ in 0..10 {
            let requests = desk.log_requests();
            assert_eq!(requests.len(), logs::BATCH);
            seen.extend(requests.into_iter().map(|request| request.id));
        }
        assert_eq!(seen, (0..40).collect::<Vec<_>>());
    }

    #[test]
    fn pending_log_io_never_blocks_a_poll_or_overwrites_a_later_pause() {
        let mut desk = Desk::default();
        let mut run = Run::from_parts(1, "", "", Vec::new());
        run.state = State::Running;
        run.detached = Some("pending".into());
        desk.runs.push(run);
        let request = desk.log_requests().pop().unwrap();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        desk.log_reader = Some(receiver);
        assert!(!desk.drain_detached_logs());
        assert!(
            desk.log_reader.is_some(),
            "an unfinished read stays in flight"
        );
        pause_clock(&mut desk.runs[0], "manually paused");
        sender
            .send(vec![logs::Readout {
                request,
                bytes: b"old output\n".to_vec(),
                drained: true,
                alive: true,
            }])
            .unwrap();
        assert!(!desk.drain_detached_logs());
        assert!(desk.runs[0].paused);
        assert!(desk.runs[0].output.is_empty());
        assert_eq!(
            desk.runs[0].log_read, 0,
            "stale bytes remain available to read again"
        );
    }

    #[test]
    fn dead_process_waits_for_its_final_outcome_before_auto_healing() {
        let mut desk = Desk::default();
        let mut run = Run::from_parts(1, "", "", Vec::new());
        run.state = State::Running;
        run.auto = true;
        run.detached = Some("ended".into());
        desk.runs.push(run);
        let request = desk.log_requests().pop().unwrap();
        desk.apply_log_batch(vec![logs::Readout {
            request,
            bytes: b"still catching up\n".to_vec(),
            drained: false,
            alive: false,
        }]);
        assert_eq!(desk.runs[0].state, State::Running);
        assert_eq!(desk.runs[0].heals, 0);
        let request = desk.log_requests().pop().unwrap();
        desk.apply_log_batch(vec![logs::Readout {
            request,
            bytes: b"outcome complete\n".to_vec(),
            drained: true,
            alive: false,
        }]);
        assert_eq!(desk.runs[0].state, State::Complete);
        assert_eq!(desk.runs[0].heals, 0);
    }

    /// A long log is read a slice a frame, never cut mid-line, and the
    /// whole of it arrives.
    #[test]
    fn a_long_detached_log_is_caught_up_a_slice_at_a_time() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = std::env::var_os(kaos_core::processes::ROOT_ENV);
        let root = std::env::temp_dir().join(format!("kaos-long-log-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &root);
        let lines: Vec<String> = (0..1500)
            .map(|n| format!("{n:05} {}", "x".repeat(994)))
            .collect();
        std::fs::write(
            kaos_core::processes::log_path("long"),
            lines.join("\n") + "\n",
        )
        .unwrap();
        let mut desk = Desk::default();
        let mut run = Run::from_parts(1, "\"work\"", "", Vec::new());
        run.state = State::Running;
        run.detached = Some("long".into());
        desk.runs.push(run);
        assert!(drain_logs(&mut desk));
        let first = desk.runs[0].output.len();
        assert!(
            first > 0 && first < lines.len(),
            "one slice, not the whole log: {first}"
        );
        assert!(
            desk.runs[0].output.iter().all(|line| line.len() == 1000),
            "never a cut line"
        );
        assert!(!desk.runs[0].log_finished, "more to read");
        while drain_logs(&mut desk) {}
        assert_eq!(desk.runs[0].output.as_slice(), lines.as_slice());
        assert!(desk.runs[0].log_finished);
        if let Some(old) = old {
            std::env::set_var(kaos_core::processes::ROOT_ENV, old);
        } else {
            std::env::remove_var(kaos_core::processes::ROOT_ENV);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn terminal_detached_logs_retain_the_final_tail_and_reopen_when_restarted() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = std::env::var_os(kaos_core::processes::ROOT_ENV);
        let root = std::env::temp_dir().join(format!("kaos-terminal-log-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &root);
        let path = kaos_core::processes::log_path("ended");
        std::fs::write(&path, "first line\n").unwrap();
        let mut desk = Desk::default();
        let mut run = Run::from_parts(1, "\"work\"", "", Vec::new());
        run.state = State::Running;
        run.detached = Some("ended".into());
        desk.runs.push(run);
        drain_logs(&mut desk);
        assert!(desk.runs[0].state.terminal());
        assert!(
            !desk.runs[0].log_finished,
            "one final drain follows process exit"
        );
        // Represent the last write racing the first read and liveness check.
        std::fs::write(&path, "first line\noutcome complete\n").unwrap();
        assert!(drain_logs(&mut desk));
        assert!(desk.runs[0]
            .output
            .iter()
            .any(|line| line == "outcome complete"));
        assert!(desk.runs[0].log_finished);
        assert!(!drain_logs(&mut desk));
        assert_eq!(desk.runs[0].output.len(), 2);

        desk.runs[0].state = State::Running;
        std::fs::write(&path, "first line\noutcome complete\nresumed work\n").unwrap();
        assert!(drain_logs(&mut desk));
        assert_eq!(
            desk.runs[0].output.last().map(String::as_str),
            Some("resumed work")
        );

        // A stopped row may still have a live writer finishing cleanup.
        let live = kaos_core::processes::register_self("log-test", Vec::new()).unwrap();
        desk.runs[0].detached = Some(live.clone());
        desk.runs[0].log_read = 0;
        desk.runs[0].log_finished = false;
        desk.runs[0].state = State::Complete;
        let live_log = kaos_core::processes::log_path(&live);
        std::fs::write(&live_log, "shutting down\n").unwrap();
        assert!(drain_logs(&mut desk));
        assert!(
            !desk.runs[0].log_finished,
            "a live writer can still produce cleanup output"
        );
        std::fs::write(&live_log, "shutting down\ncleanup finished\n").unwrap();
        std::fs::remove_file(kaos_core::processes::record_path(&live)).unwrap();
        assert!(drain_logs(&mut desk));
        assert_eq!(
            desk.runs[0].output.last().map(String::as_str),
            Some("cleanup finished")
        );
        assert!(desk.runs[0].log_finished);
        if let Some(old) = old {
            std::env::set_var(kaos_core::processes::ROOT_ENV, old);
        } else {
            std::env::remove_var(kaos_core::processes::ROOT_ENV);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "prints release timings for retained detached logs"]
    fn performance_audit_retired_logs() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = std::env::var_os(kaos_core::processes::ROOT_ENV);
        let root = std::env::temp_dir().join(format!("kaos-perf-retired-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &root);
        for count in [0, 100, 1000] {
            let mut desk = Desk::default();
            for n in 0..count {
                let process = format!("perf-{n}");
                std::fs::write(
                    kaos_core::processes::log_path(&process),
                    "outcome complete\n",
                )
                .unwrap();
                let mut run = Run::from_parts(n, "\"done\"", "", Vec::new());
                run.state = State::Complete;
                run.detached = Some(process);
                desk.runs.push(run);
            }
            drain_logs(&mut desk);
            let mut times = Vec::new();
            for _ in 0..30 {
                let start = Instant::now();
                drain_logs(&mut desk);
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(f64::total_cmp);
            println!(
                "PERF {}",
                serde_json::json!({"case":"retired_logs","runs":count,
                "p50_ms":times[15],"p95_ms":times[28],"max_ms":times[29]})
            );
        }
        if let Some(old) = old {
            std::env::set_var(kaos_core::processes::ROOT_ENV, old);
        } else {
            std::env::remove_var(kaos_core::processes::ROOT_ENV);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Serializes every test below that touches `KAOS_SESSION_DIR`.
    ///
    /// The variable is process-wide, and `cargo test` runs this file's tests
    /// on separate threads of the same process, so two of them setting it to
    /// different directories at once is a real race, not a hypothetical one —
    /// one test's `checkpoint_path`/`restore()` call can land in the OTHER
    /// test's directory mid-run. Not a defect in `export_run`/`import_run`
    /// or the store they read: a real `kaos` process reads this once, at
    /// startup, and never races itself.
    static SESSION_DIR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A run stopped on a port, as the child's own pause protocol would leave it.
    fn desk_awaiting_input(port: &str) -> (Desk, u64, PathBuf) {
        let mut desk = Desk::default();
        let id = desk.submit("\"work\"".to_string(), None, Path::new("."), None);
        let inlet = std::env::temp_dir().join(format!(
            "kaos-visual-inlet-test-{}-{id}-{port}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&inlet);
        let run = desk.runs.iter_mut().find(|run| run.id == id).expect("run");
        run.state = State::Running;
        run.inlet_path = Some(inlet.clone());
        pause_clock(run, &kaos_workspace::rebis_inlet::await_reason(port));
        // Submitting starts a REAL child, and `deliver_input` wakes a live job with
        // `-CONT` after writing the value. That child is a `"work"` rite against a
        // simulated mind, so it finishes in milliseconds — and once it has exited the
        // signal fails, so delivery reported failure although the value was written.
        //
        // Whether the child is still alive when the test gets there depends on machine
        // load, which is why this failed about one run in four under the full suite and
        // never on its own. These tests are about the inlet, not about process control:
        // dropping the job makes them test what they are named for.
        desk.jobs.clear();
        (desk, id, inlet)
    }

    /// The whole seam across a real process boundary, without a model.
    ///
    /// A live `kaos rebis run` refuses the simulated mind, so the child here is a
    /// stand-in that speaks the same protocol the real one does: announce the
    /// stop on the marker line, suspend itself, and on waking read the delivery
    /// file. What is under test is this side of it — the environment handed over,
    /// the marker parsed, the value written before the resume, and the signal
    /// that lands.
    /// Confirming a live mode in the run modal must actually start the run.
    ///
    /// The bug: `Authority::Ask` is the default, so any live mode created the
    /// run in `AwaitingPermission` — queued behind a second prompt for the
    /// decision the modal had just taken. The modal closed and nothing ran.
    #[test]
    fn a_live_run_starts_once_its_mode_has_been_chosen() {
        let cwd = std::env::temp_dir();
        let mut desk = Desk::default();
        desk.mode = Mode::Direct;
        assert_eq!(desk.authority, Authority::Ask, "the default this guards");

        // What the modal now does on confirm.
        desk.authority = Authority::Once;
        let id = desk.submit("\"work\"".to_string(), None, &cwd, None);
        let state = desk
            .runs
            .iter()
            .find(|run| run.id == id)
            .map(|run| run.state);
        assert_ne!(
            state,
            Some(State::AwaitingPermission),
            "the mode choice is the authorisation; asking twice strands the run"
        );
    }

    /// A run stopped for input shows what it asked.
    ///
    /// The port names the channel, not the question — a bare `(&)` carries no
    /// text — so without this a person was asked to answer something they
    /// could not see.
    #[test]
    fn a_run_awaiting_input_can_say_what_it_asked() {
        let mut run = Run::from_parts(1, "\"work\"", "", Vec::new());
        for line in [
            "event    module money/authority loaded",
            "Type LIVE to authorise real orders, or anything else for paper.",
            "paused      \u{23f8} run suspended \u{00b7} p resumes",
        ] {
            run.output.push(line.to_string());
        }
        let asked = run.awaited_question();
        assert!(
            asked.iter().any(|line| line.contains("Type LIVE")),
            "the model's own words survive: {asked:?}"
        );
        // The harness's bookkeeping is not the question.
        assert!(
            !asked.iter().any(|line| line.starts_with("paused")),
            "a pause notice is not what it asked: {asked:?}"
        );
        assert!(
            !asked.iter().any(|line| line.starts_with("event ")),
            "nor is a module load: {asked:?}"
        );
    }

    /// An ask that runs before anything still says what it wants.
    ///
    /// `(&)` placed first — so a person is not kept waiting behind the
    /// machine's own work — has no output to have asked in, and a quoted
    /// string in Rebis is a model call, so the program cannot cheaply print a
    /// question. The author's comment above the ask is the question, and it
    /// costs nothing to read.
    #[test]
    fn an_ask_with_nothing_said_yet_falls_back_to_the_source() {
        let source = "\
; ── the question ──────────────────────────────\n\
; Type LIVE to authorise real orders.\n\
; Anything else is paper.\n\
(= mandate (&)\n\
  \"work\")\n";
        let mut run = Run::from_parts(1, source, "", Vec::new());
        run.paused = true;
        run.pause_reason = Some(kaos_workspace::rebis_inlet::await_reason("mandate"));

        let asked = run.awaited_question();
        assert!(
            asked.iter().any(|line| line.contains("Type LIVE")),
            "the author's own words: {asked:?}"
        );
        assert!(
            !asked.iter().any(|line| line.contains("──")),
            "a rule-off is punctuation, not speech: {asked:?}"
        );

        // What the run actually said still wins when it said anything.
        run.output
            .push("Which instrument should I trade?".to_string());
        assert!(
            run.awaited_question()
                .iter()
                .any(|line| line.contains("Which instrument")),
            "speech beats the comment"
        );
    }

    /// A paused run stays resumable, whatever else has been decided about it.
    ///
    /// A SIGSTOPped process is alive, merely stopped — but the registry's
    /// `alive()` and the pane's "only a running run can be paused" both read
    /// it as finished, so a run that stopped for input and was then marked
    /// terminal lost its resume button with the process still sitting there.
    #[test]
    fn pausing_a_detached_run_records_that_it_is_paused() {
        // The signal went out and nothing else happened: `run.paused` stayed
        // false, so the panel still showed the run live, the clock kept
        // counting, and pressing the button again sent `-STOP` to a process
        // already stopped instead of `-CONT`. The run was then suspended with
        // no way back — one sat in state `T` for five hours that way.
        //
        // The registry has no such process, so the signal fails and the run is
        // left alone; what this pins is that BOTH branches do their
        // bookkeeping through one path, rather than only the job branch.
        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(1, "\"work\"", "", Vec::new()));
        if let Some(run) = desk.runs.first_mut() {
            run.state = State::Running;
            run.detached = Some("no-such-process".to_string());
        }
        desk.selected = Some(1);
        desk.toggle_pause_selected(std::path::Path::new("."));
        assert!(
            desk.notice.is_some(),
            "a signal that could not be delivered has to say so"
        );
        assert!(
            !desk.runs[0].paused,
            "and must not claim a pause it did not achieve"
        );
    }

    /// A direct resume keeps the run's captured model. The resume modal is
    /// where a person may deliberately choose a different one.
    ///
    /// The desk's own `start` deliberately reads a QUEUED run's frozen
    /// `model` field rather than the live Settings value, so a run sitting in
    /// the queue cannot silently change mind while it waits. Resuming after a
    /// pause was routed through the exact same field and so inherited the
    /// exact same freeze. A changed desk picker is never an instruction to
    /// rewrite the configuration of an existing run.
    #[test]
    fn resuming_a_stopped_run_keeps_its_captured_model() {
        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(3, "\"work\"", "", Vec::new()));
        if let Some(run) = desk.runs.first_mut() {
            run.paused = false;
            run.state = State::Cancelled;
            run.model = "ollama:qwen3:14b".to_string();
        }
        desk.model = "claude:opus5".to_string();
        desk.selected = Some(3);
        desk.toggle_pause_selected(std::path::Path::new("."));
        assert_eq!(
            desk.runs[0].model, "ollama:qwen3:14b",
            "resume must not silently replace the run's saved model"
        );
        assert!(
            desk.runs[0]
                .output
                .iter()
                .any(|line| line.contains("retrying captured source")),
            "the resume should be visible in the run's own log: {:?}",
            desk.runs[0].output
        );
        desk.cancel_selected(std::path::Path::new("."));
    }

    /// The queue itself is untouched: a run still sitting in `Queued` must not
    /// pick up a later model change until it is explicitly resumed, which is
    /// the one case this fix does not touch.
    #[test]
    fn a_queued_run_does_not_drift_with_a_later_model_change() {
        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(4, "\"work\"", "", Vec::new()));
        if let Some(run) = desk.runs.first_mut() {
            run.model = "ollama:qwen3:14b".to_string();
        }
        desk.model = "claude:opus5".to_string();
        assert_eq!(
            desk.runs[0].model, "ollama:qwen3:14b",
            "merely changing the picker must not reach into an already-queued run"
        );
    }

    /// A cancelled run resumes even though cancellation necessarily cleared
    /// its live-process `paused` bit.
    #[test]
    fn a_cancelled_run_relaunches_from_its_checkpoint() {
        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(2, "\"work\"", "", Vec::new()));
        if let Some(run) = desk.runs.first_mut() {
            run.paused = false;
            run.state = State::Cancelled;
        }
        desk.selected = Some(2);
        desk.toggle_pause_selected(std::path::Path::new("."));
        assert_ne!(
            desk.notice.as_deref(),
            Some("only a running run can be paused"),
            "the run someone is trying to rescue is exactly the stopped one"
        );
        assert_eq!(desk.runs[0].state, State::Running);
        assert!(desk.jobs.iter().any(|job| job.id == 2));
        desk.cancel_selected(std::path::Path::new("."));
    }

    #[test]
    fn a_completed_run_is_still_resumable_until_deleted() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let root =
            std::env::temp_dir().join(format!("kaos-complete-resume-{}", std::process::id()));
        std::env::set_var("KAOS_SESSION_DIR", &root);
        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(23, "\"work\"", "", Vec::new()));
        desk.selected = Some(23);

        desk.toggle_pause_selected(std::path::Path::new("."));
        assert!(desk.jobs.iter().any(|job| job.id == 23));
        assert_eq!(desk.runs[0].state, State::Running);
        desk.cancel_selected(std::path::Path::new("."));

        let checkpoint = kaos_core::run_model::store::checkpoint_path(23);
        std::fs::create_dir_all(checkpoint.parent().unwrap()).unwrap();
        std::fs::write(&checkpoint, "KAOS_REBIS_PROMPTS_V1\n").unwrap();
        desk.remove_selected();
        assert!(!checkpoint.exists(), "only deletion removes the journal");
        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_run_survives_export_and_import_with_its_journal_intact() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let root = std::env::temp_dir().join(format!("kaos-export-import-{}", std::process::id()));
        std::env::set_var("KAOS_SESSION_DIR", &root);
        let mut desk = Desk::default();
        let mut run = Run::from_parts(
            90071,
            "\"do the thing\"",
            "",
            vec!["output line".to_string()],
        );
        run.state = State::Complete;
        desk.runs.push(run);
        // The import lands on `next_id`, which on a fresh desk is 1 — and
        // `run-1.checkpoint` is exactly the file the tests that spawn a real
        // child hand that child to write. They do not take the lock above
        // (nor can they usefully: the child outlives the call), so the
        // journal this test then reads back was intermittently truncated by
        // somebody else's `kaos rebis run`. Importing out at 90_072 puts the
        // path somewhere no other test names.
        desk.next_id = 90_072;

        // A real completed prompt in the journal `export_run` should pick up
        // from disk — not something the row itself carries.
        let journal =
            rebis_lang::Journal::open(kaos_core::run_model::store::checkpoint_path(90071));
        journal
            .record(
                &rebis_lang::ExecutionScope::root(),
                0,
                "hello",
                Some("world"),
            )
            .unwrap();

        let bundle_path = std::env::temp_dir().join(format!(
            "kaos-export-import-bundle-{}.rebisrun",
            std::process::id()
        ));
        desk.export_run(90071, &bundle_path).unwrap();

        let imported_id = desk.import_run(&bundle_path).unwrap();
        assert_ne!(
            imported_id, 90071,
            "imported as a new row, not overwriting the original"
        );
        let imported = desk
            .runs
            .iter()
            .find(|run| run.id == imported_id)
            .expect("imported row");
        assert_eq!(imported.source, "\"do the thing\"");
        assert!(imported
            .output
            .as_slice()
            .contains(&"output line".to_string()));
        assert!(
            imported.detached.is_none(),
            "no process on this machine can own it"
        );
        assert!(
            imported.state.terminal(),
            "so it is immediately resumable, not stuck queued"
        );

        let imported_journal =
            rebis_lang::Journal::open(kaos_core::run_model::store::checkpoint_path(imported_id));
        assert_eq!(
            imported_journal.replay(&rebis_lang::ExecutionScope::root(), 0, "hello"),
            rebis_lang::Replay::Hit(Some("world".to_string())),
            "the journal moved with the bundle, under the new row's own path"
        );

        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_file(bundle_path);
    }

    #[test]
    fn a_supervised_run_that_fell_over_waits_for_a_person() {
        let cwd = std::env::current_dir().expect("cwd");
        let mut desk = Desk::default();
        desk.authority_remembered = true;
        let id = desk.submit("\"work\"".to_string(), None, &cwd, None);
        desk.settle_exit(id, 1);
        let run = desk.runs.iter().find(|run| run.id == id).expect("row");
        assert!(run.paused, "paused, and resumable");
        assert_eq!(run.heals, 0);
        assert!(run.heal_at.is_none(), "nothing booked without the stance");
    }

    #[test]
    fn an_auto_run_that_fell_over_books_its_own_retry() {
        let cwd = std::env::current_dir().expect("cwd");
        let mut desk = Desk::default();
        desk.authority_remembered = true;
        desk.auto = true;
        let id = desk.submit("\"work\"".to_string(), None, &cwd, None);
        desk.settle_exit(id, 1);
        let run = desk.runs.iter().find(|run| run.id == id).expect("row");
        assert_eq!(run.heals, 1);
        assert!(run.heal_at.is_some(), "a retry is booked");
        // Booked in the FUTURE. Relaunching the instant a child dies is how a
        // provider outage becomes a thousand runs a minute.
        assert!(
            run.heal_at.is_some_and(|at| at > Instant::now()),
            "and not immediately"
        );
        assert!(
            run.output.iter().any(|line| line.starts_with("healing")),
            "and it says so: {:?}",
            run.output.as_slice()
        );
    }

    #[test]
    fn a_refused_gate_is_never_healed_however_auto_the_run_is() {
        let cwd = std::env::current_dir().expect("cwd");
        let mut desk = Desk::default();
        desk.authority_remembered = true;
        desk.auto = true;
        let id = desk.submit("\"work\"".to_string(), None, &cwd, None);
        desk.settle_exit(id, kaos_core::outcome::ABSTAINED_EXIT);
        let run = desk.runs.iter().find(|run| run.id == id).expect("row");
        assert_eq!(run.state, State::Abstained, "a verdict, not a crash");
        assert_eq!(run.heals, 0);
        assert!(
            run.heal_at.is_none(),
            "re-running for a better verdict is how a guardrail becomes a formality"
        );
    }

    /// A budget somebody set on purpose is honoured, and its exhaustion is
    /// announced.
    ///
    /// The budget is only reachable when it is asked for now: the default is
    /// unbounded, because `--auto` also arms the child's own `restart_in_place`
    /// supervisor, which never gave up — a desk that stopped at six meant one
    /// run behaved two ways depending on which half saw the failure.
    #[test]
    fn a_heal_budget_that_was_asked_for_is_spent_and_then_the_run_is_left_alone() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        const BUDGET: usize = 3;
        std::env::set_var(kaos_core::auto::ATTEMPTS_ENV, BUDGET.to_string());
        let cwd = std::env::current_dir().expect("cwd");
        let mut desk = Desk::default();
        desk.authority_remembered = true;
        desk.auto = true;
        let id = desk.submit("\"work\"".to_string(), None, &cwd, None);
        for _ in 0..BUDGET {
            desk.settle_exit(id, 1);
            // Clear the booking as `settle_heals` would, without waiting.
            if let Some(run) = desk.runs.iter_mut().find(|run| run.id == id) {
                run.heal_at = None;
            }
        }
        desk.settle_exit(id, 1);
        let run = desk.runs.iter().find(|run| run.id == id).expect("row");
        assert_eq!(run.heals, BUDGET, "no more than the budget");
        assert!(run.heal_at.is_none(), "and nothing further booked");
        assert!(
            run.output.iter().any(|line| line.contains("budget spent")),
            "said plainly, or it is indistinguishable from never being on: {:?}",
            run.output.as_slice()
        );
        std::env::remove_var(kaos_core::auto::ATTEMPTS_ENV);
    }

    /// The desk honors an explicit unlimited budget, including with saved config.
    #[test]
    fn an_auto_run_keeps_being_healed_past_any_fixed_budget() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::set_var(kaos_core::auto::ATTEMPTS_ENV, "unlimited");
        let cwd = std::env::current_dir().expect("cwd");
        let mut desk = Desk::default();
        desk.authority_remembered = true;
        desk.auto = true;
        let id = desk.submit("\"work\"".to_string(), None, &cwd, None);
        // Well past the six this used to give up at.
        for _ in 0..20 {
            desk.settle_exit(id, 1);
            if let Some(run) = desk.runs.iter_mut().find(|run| run.id == id) {
                run.heal_at = None;
            }
        }
        desk.settle_exit(id, 1);
        let run = desk.runs.iter().find(|run| run.id == id).expect("row");
        assert_eq!(run.heals, 21, "every failure booked a retry");
        assert!(
            run.heal_at.is_some(),
            "and the next one is booked rather than waiting for a person"
        );
        assert!(
            !run.output.iter().any(|line| line.contains("budget spent")),
            "nothing gave up: {:?}",
            run.output.as_slice()
        );
        std::env::remove_var(kaos_core::auto::ATTEMPTS_ENV);
    }

    #[test]
    fn an_auto_run_does_not_stop_to_be_authorised() {
        let cwd = std::env::current_dir().expect("cwd");
        let mut desk = Desk::default();
        desk.mode = Mode::Direct;
        // The ordinary case: a live run waits for allow-once / allow-session.
        let supervised = desk.submit("\"one\"".to_string(), None, &cwd, None);
        assert_eq!(
            desk.runs
                .iter()
                .find(|run| run.id == supervised)
                .map(|run| run.state),
            Some(State::AwaitingPermission)
        );
        // Ticking full auto IS the authorisation. A stance whose whole promise
        // is "it will not stop" that parked its first run behind a prompt would
        // be a stance that does nothing.
        desk.auto = true;
        let auto = desk.submit("\"two\"".to_string(), None, &cwd, None);
        let state = desk
            .runs
            .iter()
            .find(|run| run.id == auto)
            .map(|run| run.state);
        assert_ne!(
            state,
            Some(State::AwaitingPermission),
            "it went straight to the lane rather than behind a prompt"
        );
    }

    #[test]
    fn a_queued_run_keeps_the_mind_it_was_queued_with() {
        let cwd = std::env::current_dir().expect("cwd");
        let mut desk = Desk::default();
        desk.mode = Mode::Direct;
        desk.authority_remembered = true;
        desk.model = "ollama:qwen3:4b".to_string();
        let first = desk.submit("\"one\"".to_string(), None, &cwd, None);

        // The picker moves while the first run is still waiting in the lane.
        desk.model = "claude:opus5".to_string();
        let second = desk.submit("\"two\"".to_string(), None, &cwd, None);

        let model = |id: u64| {
            desk.runs
                .iter()
                .find(|run| run.id == id)
                .map(|run| run.model.clone())
                .expect("row")
        };
        assert_eq!(
            model(first),
            "ollama:qwen3:4b",
            "queued with, not started with"
        );
        assert_eq!(model(second), "claude:opus5");
    }

    /// A conversation with no model of its own — or the `sim` it captured
    /// while KAOS_MODEL was empty — talks to whatever KAOS_MODEL says now; one
    /// somebody picked a model for keeps it.
    #[test]
    fn a_conversation_without_a_choice_follows_kaos_model() {
        assert!(follows_default(""));
        assert!(follows_default("  sim "));
        assert_eq!(effective_model(""), configured_model());
        assert_eq!(effective_model("sim"), configured_model());
        assert!(!follows_default("ollama:qwen3:4b"));
        assert_eq!(effective_model(" ollama:qwen3:4b "), "ollama:qwen3:4b");
    }

    #[test]
    fn an_empty_picker_follows_the_configured_binding() {
        let mut desk = Desk::default();
        assert_eq!(
            desk.chosen_model(),
            configured_model(),
            "an untouched desk runs on whatever Settings says"
        );
        desk.model = "  sim  ".to_string();
        assert_eq!(
            desk.chosen_model(),
            "sim",
            "trimmed, so a stray space is not a model"
        );
    }

    #[test]
    fn an_exported_run_carries_its_mind() {
        let mut run = Run::from_parts(7, "\"do the thing\"", "", vec!["output line".to_string()]);
        run.mode = Mode::Chaos;
        run.model = "openrouter/anthropic/claude-sonnet-4.5".to_string();
        run.lane = Lane::Parallel;
        run.think = Think::High;
        run.auto = true;
        run.as_chat = true;
        run.access = kaos_core::run_model::Access::Anywhere;
        run.elevation = kaos_core::run_model::Elevation::Permitted;
        let restored = Run::decode(7, &run.encode()).expect("decode");
        assert_eq!(restored.model, run.model);
        assert_eq!(restored.lane, run.lane);
        assert_eq!(restored.think, run.think);
        assert_eq!(restored.auto, run.auto);
        assert_eq!(restored.as_chat, run.as_chat);
        assert_eq!(restored.access, run.access);
        assert_eq!(restored.elevation, run.elevation);
    }

    #[test]
    fn a_restarted_run_keeps_its_file_precise_program_root() {
        // `cwd` is the project the desk was opened against; `source_path` is
        // the (possibly nested) file the program actually came from, and
        // `program_root` prefers the latter. A restart that lost this field
        // silently fell back to `cwd`, which is wrong for any file that is
        // not at the project's own root — the undefined-macros failure this
        // guards against.
        let mut run = Run::from_parts(7, "((# loki/tools) (loki-tools))", "", Vec::new());
        run.working_dir = PathBuf::from("/project");
        run.source_path = Some(PathBuf::from("/project/programs/foo.rebis"));
        let restored = Run::decode(7, &run.encode()).expect("decode");
        assert_eq!(restored.source_path, run.source_path);
        assert_eq!(
            program_root(restored.source_path.as_deref()),
            Some(PathBuf::from("/project/programs"))
        );
    }

    #[test]
    fn importing_a_bundle_with_no_recognizable_trailer_still_seats_a_row() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let root = std::env::temp_dir().join(format!("kaos-import-bare-{}", std::process::id()));
        std::env::set_var("KAOS_SESSION_DIR", &root);
        let mut desk = Desk::default();
        let bundle = rebis_lang::Bundle {
            source: "\"a program from somewhere else\"".to_string(),
            journal: rebis_lang::Journal::new(),
            trailer: b"not a Run::encode payload".to_vec(),
        };
        let bundle_path =
            std::env::temp_dir().join(format!("kaos-import-bare-{}.rebisrun", std::process::id()));
        bundle.write_to(&bundle_path).unwrap();

        let id = desk.import_run(&bundle_path).unwrap();
        let imported = desk.runs.iter().find(|run| run.id == id).expect("row");
        assert_eq!(imported.source, "\"a program from somewhere else\"");

        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_file(bundle_path);
    }

    #[test]
    fn a_paused_run_is_not_settled_and_keeps_its_resume() {
        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(1, "\"work\"", "", Vec::new()));
        if let Some(run) = desk.runs.first_mut() {
            run.detached = Some("no-such-process".to_string());
            run.state = State::Running;
            run.paused = true;
            run.pause_reason = Some(kaos_workspace::rebis_inlet::await_reason("mandate"));
        }
        // The registry cannot find it, which for an unpaused run means done.
        drain_logs(&mut desk);
        assert!(
            !desk.runs[0].state.terminal(),
            "a paused run is waiting, not finished: {:?}",
            desk.runs[0].state
        );
        assert!(desk.runs[0].paused, "and it is still paused");
        assert_eq!(
            desk.runs[0].awaiting_port(),
            Some("mandate"),
            "so the input field and the resume button both still apply"
        );
    }

    /// A process this desk did not start can still be opened as a run.
    ///
    /// The Processes tab could point at one while the Runs tab pretended it
    /// did not exist — so the button led nowhere for anything started from a
    /// terminal or before this window opened.
    /// A registry sweep must not seat a second row for a run this desk is
    /// already streaming.
    ///
    /// Every `kaos rebis run` registers itself, foreground jobs included. The
    /// sweep found those records unclaimed and adopted each one as a NEW,
    /// detached row — which then read its output from a registry log nothing
    /// was writing, because the real output was going down this desk's pipe. So
    /// one run showed as two: one working, one stuck on "waiting for stream
    /// output" for as long as it lived. `Run::registry` is how a row says the
    /// record is already its own.
    #[test]
    fn a_registry_sweep_does_not_seat_a_second_row_for_a_run_already_being_streamed() {
        let mut desk = Desk::default();
        let mut run = Run::from_parts(1, "\"work\"", "", Vec::new());
        run.state = State::Running;
        run.registry = Some("proc-mine".to_string());
        desk.runs.push(run);
        desk.next_id = 2;

        let record = kaos_core::processes::Record {
            id: "proc-mine".to_string(),
            pid: 4321,
            label: "work".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: 0,
            argv: vec!["rebis".into(), "run".into(), "work.rebis".into()],
        };
        assert_eq!(desk.adopt(&record), 1, "the existing row owns this record");
        assert_eq!(desk.runs.len(), 1, "and no ghost row was created");
        let run = &desk.runs[0];
        assert_eq!(run.pid, Some(4321), "the pid is filled in, so `ps` matches");
        assert!(
            run.detached.is_none(),
            "owning a record does not make a foreground run a background one"
        );
        assert_eq!(
            run.state,
            State::Running,
            "its state comes from its job, not from the sweep"
        );
    }

    /// A manual pause is not erased by the next registry sweep.
    ///
    /// The sweep re-derived a detached row's lifecycle every two seconds and
    /// re-read its pause only from a trailing pause MARKER. A manual pause
    /// writes prose, so it was cleared: the button read "resume" and then
    /// flipped back to "pause" about two seconds later, while the process
    /// stayed stopped. A `SIGSTOP`ped process is still `alive()`, so this fired
    /// exactly when the run really was paused.
    #[test]
    fn a_sweep_does_not_erase_a_pause_it_cannot_see_a_marker_for() {
        let mut desk = Desk::default();
        let mut run = Run::from_parts(1, "\"work\"", "", Vec::new());
        run.state = State::Running;
        run.detached = Some("proc-paused".to_string());
        run.registry = Some("proc-paused".to_string());
        run.pid = Some(4321);
        pause_clock(&mut run, "paused manually");
        run.output
            .push("paused      \u{23f8} run suspended".to_string());
        desk.runs.push(run);
        desk.next_id = 2;

        // A record whose process cannot be observed at all: the sweep has
        // nothing to correct the row WITH, so it must leave it alone rather
        // than reset it to a default.
        let record = kaos_core::processes::Record {
            id: "proc-paused".to_string(),
            pid: 4321,
            label: "work".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: 0,
            argv: Vec::new(),
        };
        for _ in 0..3 {
            desk.adopt(&record);
        }
        let run = &desk.runs[0];
        assert!(run.paused, "the pause survived three sweeps");
        assert_eq!(run.pause_reason.as_deref(), Some("paused manually"));
    }

    /// Resume puts a background run back in the background.
    ///
    /// `start` always spawns a foreground job and clears `detached`, so Resume
    /// quietly converted a background run into one owned by this window — and
    /// closing the window then killed work that had been detached precisely so
    /// that closing the window would not.
    #[test]
    fn resuming_a_background_run_keeps_it_in_the_background() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cwd = std::env::current_dir().expect("cwd");
        let mut desk = Desk::default();
        let mut run = Run::from_parts(1, "\"work\"", "", Vec::new());
        // Ended, which is when Resume means "start it again" rather than
        // "continue the process you have".
        run.state = State::Complete;
        run.detached = Some("proc-gone".to_string());
        run.registry = Some("proc-gone".to_string());
        desk.runs.push(run);
        desk.next_id = 2;
        desk.selected = Some(1);

        assert!(
            desk.resume_restarts(1),
            "there is no live process, so this is a restart and the modal applies"
        );
        desk.toggle_pause_selected(&cwd);

        let run = desk.runs.iter().find(|run| run.id == 1).expect("row");
        assert!(
            run.output.iter().any(|line| line.contains("background")),
            "the restart announced which kind of run it is: {:?}",
            run.output.as_slice()
        );
        assert!(
            !desk.has_live_process(1),
            "and it did NOT become a child of this window"
        );
        assert!(
            run.detached.is_some(),
            "it is still a background run afterwards"
        );
    }

    /// Continuing a suspended process is immediate; starting one again is not.
    ///
    /// The distinction the Resume button needs in order to know whether it has
    /// anything to ask: a `SIGCONT` to something mid-call has nothing to
    /// configure, and a fresh launch has every choice open again.
    #[test]
    fn resume_only_reopens_the_modal_when_it_would_start_the_run_again() {
        let mut desk = Desk::default();
        let mut ended = Run::from_parts(1, "\"work\"", "", Vec::new());
        ended.state = State::Complete;
        desk.runs.push(ended);
        assert!(
            desk.resume_restarts(1),
            "nothing is running: a fresh launch"
        );

        // A background row whose record the registry no longer has. This is
        // the case the button used to get wrong in the other direction: it
        // routed to `processes::resume`, which refuses anything not in the
        // process table, and posted that refusal as a notice instead of
        // starting the run again.
        let mut gone = Run::from_parts(2, "\"work\"", "", Vec::new());
        gone.state = State::Complete;
        gone.detached = Some("proc-no-such-record".to_string());
        gone.registry = Some("proc-no-such-record".to_string());
        desk.runs.push(gone);
        assert!(
            desk.resume_restarts(2),
            "a background run whose process has ended is relaunched, not signalled"
        );

        assert!(
            !desk.resume_restarts(99),
            "and a run that is not here asks nothing"
        );
    }

    #[test]
    fn a_process_started_elsewhere_can_be_adopted() {
        let mut desk = Desk::default();
        let record = kaos_core::processes::Record {
            id: "proc-adopted".to_string(),
            pid: 4321,
            label: "money.rebis".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: 0,
            argv: vec!["rebis".into(), "run".into(), "money.rebis".into()],
        };
        let id = desk.adopt(&record);
        let run = desk.runs.iter().find(|run| run.id == id).expect("adopted");
        assert_eq!(run.detached.as_deref(), Some("proc-adopted"));
        assert_eq!(run.pid, Some(4321));
        assert!(
            run.source.contains("money.rebis"),
            "argv is what the registry keeps"
        );
        assert_eq!(
            desk.selected,
            Some(id),
            "and it is selected, so the tab lands on it"
        );

        // Adopting the same process twice is one row, not two.
        assert_eq!(desk.adopt(&record), id);
        assert_eq!(desk.runs.len(), 1);
    }

    /// A background run comes back RUNNING, not paused.
    ///
    /// Reported from use: start a run with `background` ticked, close the
    /// window, open it again — and the row is there but reads paused, with the
    /// process working the whole time. A background run's entire promise is
    /// that closing the app does nothing to it, so a badge saying otherwise is
    /// the one thing this feature cannot get wrong.
    #[test]
    fn a_background_run_is_picked_back_up_running_rather_than_paused() {
        let _guard = super::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-background-resume-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&registry).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        // A real process, really stopped. `pause::current_run` parks a hosted
        // run with `kill -STOP` and wakes it only to look for a delivered
        // value, so a background run that hit a transient error is genuinely
        // in state `T` for almost all of the time nobody is watching it — this
        // is that, not a flag in a file.
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();
        let record = kaos_core::processes::Record {
            id: "bg-still-going".to_string(),
            pid,
            label: "rebis main.rebis".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: kaos_core::processes::now_secs(),
            argv: vec!["kaos".into(), "rebis".into(), "run".into()],
        };
        kaos_core::processes::save(&record).expect("saved");
        // What it said while the window was shut. The reason lives HERE, in the
        // registry log, and not in the row on disk — which is the whole point:
        // the row stopped being written the moment the window closed.
        std::fs::write(
            kaos_core::processes::log_path(&record.id),
            format!(
                "step     working\n{}the model timed out; retrying\n",
                kaos_agent::pause::PAUSED_MARKER
            ),
        )
        .expect("log");
        assert!(
            kaos_core::processes::pause(&record.id).is_ok(),
            "could not suspend the fixture"
        );
        for _ in 0..40 {
            if kaos_core::processes::is_stopped(pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            kaos_core::processes::is_stopped(pid),
            "the fixture never entered the stopped state"
        );

        // The row exactly as the closing window left it on disk: a detached
        // run, working, with whatever it had said so far.
        let mut before = Run::from_parts(7, "(main)", "", Vec::new());
        before.detached = Some(record.id.clone());
        before.registry = Some(record.id.clone());
        before.pid = Some(record.pid);
        before.state = State::Running;
        before.output.push("step     working".to_string());
        let restored = Run::decode(7, &before.encode()).expect("a row round trips");

        let mut desk = Desk::default();
        desk.next_id = 8;
        desk.runs.push(restored);
        // Not asserted as "news": the row is already there, which is exactly
        // the case under test. What matters is what the sweep does to it.
        pick_up_orphans(&mut desk);

        let run = desk
            .runs
            .iter()
            .find(|run| run.detached.as_deref() == Some("bg-still-going"))
            .expect("the row is still the same row");
        assert_eq!(
            run.state,
            State::Running,
            "the process never stopped, so neither did the run"
        );
        assert!(
            !run.paused,
            "nothing is going to answer a transient pause once the window that \
             started it has closed, so the desk must continue it: {:?}",
            run.pause_reason
        );
        assert!(
            !kaos_core::processes::is_stopped(pid),
            "and the badge must not be the only thing that moved \u{2014} the \
             PROCESS has to be running again"
        );

        let _ = kaos_core::processes::stop(&record.id);
        let _ = child.wait();
        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// …but a run stopped on a QUESTION stays stopped, and says what it asked.
    ///
    /// The other half of the rule above, and the one that would be expensive to
    /// get wrong: a port wait has an answer coming through the inlet, so
    /// continuing it would make the program carry on WITHOUT the value it
    /// stopped to ask for. rebis-money's mandate is that shape — a run that
    /// reached the trading loop having never been told whether it was allowed
    /// to trade.
    #[test]
    fn a_background_run_stopped_on_a_question_keeps_waiting_and_keeps_the_question() {
        let _guard = super::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-background-question-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&registry).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 30 # kaos test fixture"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawns");
        let pid = child.id();
        let record = kaos_core::processes::Record {
            id: "bg-asking".to_string(),
            pid,
            label: "rebis main.rebis".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: kaos_core::processes::now_secs(),
            argv: vec!["kaos".into(), "rebis".into(), "run".into()],
        };
        kaos_core::processes::save(&record).expect("saved");
        let asked = kaos_workspace::rebis_inlet::await_reason("mandate");
        std::fs::write(
            kaos_core::processes::log_path(&record.id),
            format!(
                "step     working\n{}{asked}\n",
                kaos_agent::pause::PAUSED_MARKER
            ),
        )
        .expect("log");
        assert!(kaos_core::processes::pause(&record.id).is_ok());
        for _ in 0..40 {
            if kaos_core::processes::is_stopped(pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(kaos_core::processes::is_stopped(pid), "fixture not stopped");

        let mut before = Run::from_parts(4, "(main)", "", Vec::new());
        before.detached = Some(record.id.clone());
        before.pid = Some(pid);
        before.state = State::Running;
        let restored = Run::decode(4, &before.encode()).expect("round trips");

        let mut desk = Desk::default();
        desk.next_id = 5;
        desk.runs.push(restored);
        pick_up_orphans(&mut desk);

        let run = desk
            .runs
            .iter()
            .find(|run| run.detached.as_deref() == Some("bg-asking"))
            .expect("the row");
        assert!(
            run.paused,
            "a question must not be answered by continuing it"
        );
        assert_eq!(
            run.pause_reason
                .as_deref()
                .and_then(kaos_workspace::rebis_inlet::awaited_port),
            Some("mandate"),
            "and the port it is waiting on survived the window closing, which \
             is what makes it answerable at all: {:?}",
            run.pause_reason
        );
        assert!(
            kaos_core::processes::is_stopped(pid),
            "the process is still parked, waiting for its value"
        );

        let _ = kaos_core::processes::stop(&record.id);
        let _ = child.wait();
        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// An ANSWERED question does not come back as a live one.
    ///
    /// This is the shape run #71 was actually in, taken from its log: it
    /// stopped for input on a port, was answered three lines later, and had
    /// been working for hours afterwards. Reopening the app showed it paused.
    ///
    /// The row on disk carries no `log_read`, so a restored run replays its log
    /// from byte zero — and the drain applied every marker it walked over as
    /// though it were the present. `clear_recovered_provider_pause` could not
    /// undo it either: it clears provider errors and never a port, on the
    /// reasoning that only a delivery answers a question. Which is true, and
    /// the delivery was right there in the next line of the same log.
    #[test]
    fn a_question_already_answered_in_the_log_does_not_come_back_as_a_live_one() {
        let _guard = super::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-answered-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&registry).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        let record = kaos_core::processes::Record {
            id: "answered-long-ago".to_string(),
            pid: std::process::id(),
            label: "rebis main.rebis".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: kaos_core::processes::now_secs(),
            argv: vec!["kaos".into(), "rebis".into(), "run".into()],
        };
        kaos_core::processes::save(&record).expect("saved");
        let asked = kaos_workspace::rebis_inlet::await_reason("trade-with-paper-or-real-money");
        std::fs::write(
            kaos_core::processes::log_path(&record.id),
            format!(
                "step     working\n\
                 {}{asked}\n\
                 event    input received on input \u{00b7} paper\n\
                 answer   paper\n\
                 event    trade-with-paper-or-real-money bound \u{00b7} paper\n\
                 model    generating turn 3\n",
                kaos_agent::pause::PAUSED_MARKER
            ),
        )
        .expect("log");

        // A row as the closing window left it: detached, working, and with no
        // record of how far into the log it had read.
        let mut before = Run::from_parts(71, "(main)", "", Vec::new());
        before.detached = Some(record.id.clone());
        before.pid = Some(record.pid);
        before.state = State::Running;
        let restored = Run::decode(71, &before.encode()).expect("round trips");
        assert_eq!(restored.log_read, 0, "which is what forces the full replay");

        let mut desk = Desk::default();
        desk.next_id = 72;
        desk.runs.push(restored);
        pick_up_orphans(&mut desk);
        desk.poll(Path::new("."));
        drain_logs(&mut desk);

        let run = desk
            .runs
            .iter()
            .find(|run| run.detached.as_deref() == Some("answered-long-ago"))
            .expect("the row");
        assert!(
            !run.paused,
            "the question was answered inside the log being replayed: {:?}",
            run.pause_reason
        );
        assert_eq!(run.state, State::Running, "and the run never stopped");
        // The marker is still in the transcript — it happened, and a reader
        // should be able to see that it did. It is the STATE that must not be
        // taken from it.
        assert!(
            run.output
                .iter()
                .any(|line| kaos_agent::pause::marker_reason(line).is_some()),
            "the history itself must survive the replay"
        );

        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// A run from another instance appears without anyone asking for it.
    ///
    /// Adoption already worked, but only when a person navigated to a process
    /// by name — so a run nobody thought to look for had no row, and therefore
    /// no output, no timer and no stop button. That is the case that hurts: the
    /// desk is reopened, or a second one is opened, and an earlier run is still
    /// going with nothing on screen admitting it.
    #[test]
    fn a_run_from_another_instance_is_picked_up_without_being_asked_for() {
        let _guard = super::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-pickup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&registry).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        // A record for a process that is genuinely alive, so `running` keeps
        // it: this test's own process, which is a Kaos binary under test and
        // therefore passes the pid-reuse check too.
        let record = kaos_core::processes::Record {
            id: "proc-elsewhere".to_string(),
            pid: std::process::id(),
            label: "rebis main.rebis".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: kaos_core::processes::now_secs(),
            argv: vec!["kaos".into(), "rebis".into(), "run".into()],
        };
        kaos_core::processes::save(&record).expect("saved");

        let mut desk = Desk::default();
        assert!(desk.runs.is_empty(), "a fresh desk knows nothing");
        assert!(pick_up_orphans(&mut desk), "the running record is news");
        // The record under test, not the row count. Other tests in this binary
        // start real children, and a desk-started child now registers itself
        // under the id its parent claimed for it — into whatever registry
        // `KAOS_PROCESSES_DIR` names at that moment, which during a parallel
        // run can be this test's scratch one. The claim being made here is
        // about THIS record: it was picked up without being asked for, and
        // picking up again does not duplicate it.
        let rows = |desk: &Desk| {
            desk.runs
                .iter()
                .filter(|run| run.detached.as_deref() == Some("proc-elsewhere"))
                .count()
        };
        assert_eq!(rows(&desk), 1, "and it got a row");

        // Idempotent: polling repeatedly must not pile up rows for one process.
        assert!(!pick_up_orphans(&mut desk), "nothing new the second time");
        assert_eq!(rows(&desk), 1);

        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// A run survives the window closing, like a chat does.
    #[test]
    fn a_run_is_written_down_and_read_back() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("kaos-runstore-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("KAOS_SESSION_DIR", &dir);

        let mut desk = Desk::default();
        let mut run = Run::from_parts(7, "\"work\"", "", vec!["first".into(), "second".into()]);
        run.working_dir = PathBuf::from("/project/original-worktree");
        run.detached = Some("proc-9".to_string());
        run.pid = Some(4242);
        run.state = State::Complete;
        // Not the default, deliberately: `from_parts` already defaults to
        // `Mode::Dry`, so leaving it there would not catch `decode` silently
        // discarding whatever `encode` wrote and falling back to that same
        // default for every restored row.
        run.mode = Mode::Direct;
        run.scope = Scope::Block;
        desk.runs.push(run);
        desk.persist_changed();

        let mut fresh = Desk::default();
        fresh.restore();
        let back = fresh.runs.iter().find(|run| run.id == 7).expect("restored");
        assert_eq!(back.source, "\"work\"", "the program is kept");
        assert!(
            back.output.iter().any(|line| line == "second"),
            "and its output"
        );
        assert_eq!(back.detached.as_deref(), Some("proc-9"), "and what it was");
        assert_eq!(back.pid, Some(4242));
        assert_eq!(
            back.mode,
            Mode::Direct,
            "a restored run must resume in the mode it was launched with, \
             not silently in Dry — a dry run answers every prompt with \
             nothing by design"
        );
        assert_eq!(back.scope, Scope::Block);
        assert_eq!(
            back.working_dir,
            PathBuf::from("/project/original-worktree"),
            "reopening in another directory must not retarget a resumed run"
        );
        assert!(
            back.state.terminal(),
            "a restored run is history, not a process"
        );
        // Its id cannot be handed out again.
        assert!(fresh.next_id > 7, "next_id moved past what was restored");

        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_visual_keeps_a_background_runs_input_channel() {
        let inlet = std::env::temp_dir().join(format!(
            "kaos-visual-background-inlet-test-{}",
            std::process::id()
        ));
        std::fs::write(&inlet, "waiting").unwrap();
        {
            let mut desk = Desk::default();
            let mut run = Run::from_parts(91, "(| 1)", "", Vec::new());
            run.detached = Some("background-process".to_string());
            run.pid = Some(999_999);
            run.inlet_path = Some(inlet.clone());
            desk.runs.push(run);
        }
        assert!(
            inlet.exists(),
            "closing Visual deleted a live background run's inlet"
        );
        let _ = std::fs::remove_file(inlet);
    }

    #[test]
    fn adopting_a_fresh_live_record_seeds_its_clock() {
        // The first sweep that sees a live process with no existing row takes
        // the fresh-adoption path in adopt(): it seats the row Running straight
        // from `from_parts`, whose clock is a pinned one second that never
        // advances — the sweep's reconnect branch only fires when the row was
        // NOT already Running, so nothing ever corrected it. The fresh path
        // must seed the real age from the record, as a reconnect does.
        let record = kaos_core::processes::Record {
            id: "fresh-live-seed".to_string(),
            pid: std::process::id(),
            label: "seen for the first time".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: kaos_core::processes::now_secs().saturating_sub(120),
            argv: vec!["kaos".into(), "rebis".into(), "run".into()],
        };
        let mut desk = Desk::default();
        desk.adopt(&record);
        let run = desk
            .runs
            .iter()
            .find(|run| run.pid == Some(record.pid))
            .unwrap();
        assert_eq!(run.state, State::Running);
        assert!(run.elapsed.is_none(), "a seeded clock must not stay pinned");
        assert!(run.elapsed() >= Duration::from_secs(119));
    }

    /// Past the history cap a run is not read at all, unless its process lives.
    #[test]
    fn only_the_newest_runs_are_read_back() {
        // The run store is `KAOS_SESSION_DIR/runs`, and that variable is
        // process-wide: this test used to share `scratch_session_store()`'s
        // directory with every other test in the binary, so the rows it read
        // were its fixture plus whatever else was writing runs at the time.
        // In the full suite that was 147 rows, and the fixture could not
        // answer for itself. Hold the file's run-store lock and point the
        // store at a scratch of this test's own for the duration.
        let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _dir_guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::tests::scratch_session_store();
        let root = std::env::temp_dir().join(format!(
            "kaos-newest-runs-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("scratch run store");
        // The var is put BACK, not cleared: `scratch_session_store()` sets it
        // once for the whole process and the tests above and below still want
        // that value.
        let previous = std::env::var_os("KAOS_SESSION_DIR");
        std::env::set_var("KAOS_SESSION_DIR", &root);
        let first = kaos_core::run_model::store::next_id() + 1000;
        let ids: Vec<u64> = (first..first + MAX_RUN_HISTORY as u64 + 5).collect();
        for id in &ids {
            let body = Run::from_parts(*id, "(saved)", "", Vec::new()).encode();
            kaos_core::run_model::store::save_behind(*id, &body);
        }
        let read = read_saved_runs();
        assert!(
            read.iter().any(|run| run.id == *ids.last().unwrap()),
            "the newest came back"
        );
        assert!(
            !read.iter().any(|run| run.id == first),
            "the oldest was read anyway"
        );
        // Exactly the window: five ids past the cap, the oldest five dropped.
        // The old bound was `MAX_RUN_HISTORY + 8`, which could not fail until
        // the leak was nine rows wide.
        assert_eq!(read.len(), MAX_RUN_HISTORY, "{} rows read", read.len());
        for id in ids {
            let _ = kaos_core::run_model::store::forget(id);
        }
        match previous {
            Some(value) => std::env::set_var("KAOS_SESSION_DIR", value),
            None => std::env::remove_var("KAOS_SESSION_DIR"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The window paints before saved runs arrive, and nothing done meanwhile
    /// may collide with them: a run started during the read takes a fresh id,
    /// and live runs are not adopted until their saved rows are in.
    #[test]
    fn restoring_behind_the_window_keeps_ids_and_rows_apart() {
        let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::tests::scratch_session_store();
        let saved = kaos_core::run_model::store::next_id() + 40;
        let body = Run::from_parts(saved, "(saved)", "", Vec::new()).encode();
        kaos_core::run_model::store::save_behind(saved, &body);

        let mut desk = Desk::default();
        desk.restore_behind();
        assert!(
            desk.next_id > saved,
            "a new run could overwrite run {saved}"
        );

        // Held open by hand so the read is certainly still under way.
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        let real = desk
            .restoring
            .replace(receive)
            .expect("a read is under way");
        assert!(desk.polling(), "the window must keep waking until it lands");
        desk.poll(Path::new("."));
        assert!(desk.restoring());
        assert!(
            desk.orphan_scan.is_none(),
            "adopted live runs before their rows"
        );

        let late = Run::from_parts(desk.next_id, "(new)", "", Vec::new());
        let late_id = late.id;
        desk.runs.push(late);
        send.send(real.recv_timeout(Duration::from_secs(30)).unwrap())
            .unwrap();
        desk.poll(Path::new("."));
        assert!(!desk.restoring());
        assert!(
            desk.runs.iter().any(|run| run.id == saved),
            "the saved run came back"
        );
        assert_eq!(desk.runs.iter().filter(|run| run.id == late_id).count(), 1);
        assert!(
            desk.runs.windows(2).all(|pair| pair[0].id < pair[1].id),
            "oldest first"
        );
        let _ = kaos_core::run_model::store::forget(saved);
    }

    #[test]
    fn adopting_a_restored_live_run_restarts_its_clock_and_animation() {
        let record = kaos_core::processes::Record {
            id: "restored-live-spinner".to_string(),
            pid: std::process::id(),
            label: "live after reopen".to_string(),
            cwd: std::path::PathBuf::from("/tmp"),
            started: kaos_core::processes::now_secs().saturating_sub(30),
            argv: vec!["kaos".into(), "rebis".into(), "run".into()],
        };
        let mut run = Run::from_parts(17, "(| 1)", "", vec!["prior history".into()]);
        run.detached = Some(record.id.clone());
        run.pid = Some(record.pid);
        run.state = State::Complete;
        run.elapsed = Some(Duration::from_secs(4));
        let mut desk = Desk::default();
        desk.runs.push(run);

        desk.adopt(&record);
        let restored = desk.runs.iter().find(|run| run.id == 17).unwrap();
        assert_eq!(restored.state, State::Running);
        assert!(
            restored.elapsed.is_none(),
            "a live clock must not stay frozen"
        );
        assert!(restored.elapsed() >= Duration::from_secs(29));
        assert!(desk.has_active(), "the repaint scheduler sees the live run");
    }

    /// A background run that stops for input must offer the input field.
    ///
    /// The pause marker is protocol. The job-backed path consumed it; the
    /// detached path pushed every line verbatim, so the raw marker appeared in
    /// the output and `pause_reason` was never set — and `awaiting_port`, which
    /// is what puts the field on screen, reads exactly that. The run had
    /// stopped correctly and looked frozen.
    #[test]
    fn a_background_run_stopped_for_input_offers_the_field() {
        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(1, "\"work\"", "", Vec::new()));
        let process = format!("test-marker-{}", std::process::id());
        let path = kaos_core::processes::log_path(&process);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let marker = kaos_agent::pause::PAUSED_MARKER;
        let reason = kaos_workspace::rebis_inlet::await_reason("mandate");
        if std::fs::write(&path, format!("working\n{marker}{reason}\n")).is_err() {
            return; // no registry directory here
        }
        if let Some(run) = desk.runs.first_mut() {
            run.detached = Some(process.clone());
            run.state = State::Running;
        }
        drain_logs(&mut desk);

        let run = &desk.runs[0];
        assert!(run.paused, "the marker means it stopped");
        assert_eq!(
            run.awaiting_port(),
            Some("mandate"),
            "and the port is what puts the field on screen"
        );
        // The marker STAYS in the stream. It used to be rewritten into prose
        // here, which meant the protocol was gone before any view could choose
        // to show it — and a raw view cannot un-destroy what ingest deleted.
        // What it must not do is reach a reader untranslated; that is
        // `plain_english`'s job, tested beside the renderer.
        assert!(
            run.output.iter().any(|line| line.contains(marker)),
            "the stream keeps what it was given: {:?}",
            run.output
        );
        let _ = std::fs::remove_file(path);
    }

    /// Forgetting a process must not strand its run.
    ///
    /// `reap` drops every ended record and its log. A row that settled only on
    /// "found, and not alive" stayed RUNNING forever once its record was gone
    /// — the two views destroying each other's state instead of owning their
    /// own.
    #[test]
    fn a_run_whose_record_was_forgotten_settles() {
        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(1, "\"work\"", "", Vec::new()));
        if let Some(run) = desk.runs.first_mut() {
            // A registry id that certainly does not exist: forgotten, reaped,
            // or from a session before this one.
            run.detached = Some("no-such-process-ever".to_string());
            run.state = State::Running;
        }
        drain_logs(&mut desk);
        assert!(
            desk.runs[0].state.terminal(),
            "a row cannot claim to be running something unobservable: {:?}",
            desk.runs[0].state
        );
    }

    /// A background run's output reaches its row.
    ///
    /// The child writes to the registry log rather than to a pipe this window
    /// holds, so without this the row showed state and nothing else — a run
    /// you could see was alive and could not see working.
    #[test]
    fn a_background_runs_log_fills_its_row() {
        // The registry root is process-wide and resolved afresh on every
        // `log_path` call, so a concurrent test that repoints it between the
        // write and the drain sends this log into the wrong directory and the
        // drain reads nothing. Every test that touches the registry holds
        // REGISTRY_LOCK (see its declaration) and aims it at a scratch
        // directory; this one now does both.
        let _guard = super::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-runs-log-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&registry).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);

        let mut desk = Desk::default();
        desk.runs
            .push(Run::from_parts(1, "\"work\"", "", Vec::new()));
        // Point a row at a log with content already in it.
        let process = format!("test-log-{}", std::process::id());
        let path = kaos_core::processes::log_path(&process);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let wrote = std::fs::write(&path, "first line\nsecond line\n").is_ok();
        if let Some(run) = desk.runs.first_mut() {
            run.detached = Some(process.clone());
        }

        if wrote {
            assert!(drain_logs(&mut desk), "new output is a change");
            let seen = desk.runs[0].output.len();
            assert!(seen >= 2, "both lines land in the row: {seen}");

            // Read once, not repeatedly: a second drain with no new bytes adds
            // nothing, or the row would grow without bound every frame.
            assert!(!drain_logs(&mut desk), "nothing new is not a change");
            assert_eq!(desk.runs[0].output.len(), seen, "and nothing is duplicated");
        }
        // Restore the process-wide pointer even on the write-failed path, or
        // every later test inherits this scratch and one vanished directory.
        std::env::remove_var(kaos_core::processes::ROOT_ENV);
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// A background run is one of your runs, not a stranger.
    ///
    /// It used to be created outside the desk entirely, so "background" read
    /// as "gone": no row, no state, no way to stop it from the pane that
    /// started it. It seats here now, marked, with the registry id it is
    /// controlled through.
    #[test]
    fn a_background_run_is_seated_and_marked() {
        let cwd = std::env::temp_dir();
        let mut desk = Desk::default();
        desk.mode = Mode::Dry;
        let before = desk.runs.len();
        // `detach` spawns, so only assert the seating contract it promises
        // when the spawn succeeds; a sandbox without process control is not a
        // failure of this logic.
        if desk.detach("\"work\"", &cwd, None).is_ok() {
            assert_eq!(desk.runs.len(), before + 1, "the run takes a row");
            let run = desk.runs.last().expect("seated");
            assert!(run.detached.is_some(), "it carries its registry id");
            assert!(
                run.status_label().contains("background"),
                "and says so: {}",
                run.status_label()
            );
            // The pid is what a person reaches for when they go looking
            // outside Kaos — in `ps`, in Activity Monitor, in a `kill`.
            let pid = run.pid.expect("a detached run knows its pid");
            // The spinner replaces the whole status label while a run works,
            // so the mark has to survive on its own or a running background
            // run is indistinguishable from any other.
            assert!(
                run.detached_mark().contains("background"),
                "the mark stands alone: {}",
                run.detached_mark()
            );
            assert!(run.detached_mark().contains(&format!("pid {pid}")));
            assert!(
                run.status_label().contains(&format!("pid {pid}")),
                "and carries it: {}",
                run.status_label()
            );
            assert_eq!(desk.selected, Some(run.id), "and is selected like any run");
        }
    }

    /// A run whose process is gone must not hold the serial lane.
    ///
    /// The bug: `State::Running` alone counted as busy, so a run whose child
    /// died without `poll` observing the exit wedged the lane permanently.
    /// Every later serial run sat in `Queued` — the modal appeared, the run was
    /// created, and nothing ever started it.
    #[test]
    fn a_dead_run_does_not_wedge_the_serial_lane() {
        let cwd = std::env::temp_dir();
        let mut desk = Desk::default();
        desk.mode = Mode::Dry;
        desk.lane = Lane::Serial;

        let stale = desk.submit("\"one\"".to_string(), None, &cwd, None);
        // Force the shape the bug needs: the row says Running, no job exists.
        desk.jobs.clear();
        if let Some(run) = desk.runs.iter_mut().find(|run| run.id == stale) {
            run.state = State::Running;
        }

        let next = desk.submit("\"two\"".to_string(), None, &cwd, None);
        desk.start_ready_in(&cwd);
        let state = desk
            .runs
            .iter()
            .find(|run| run.id == next)
            .map(|run| run.state);
        assert_ne!(
            state,
            Some(State::Queued),
            "a run behind a dead one must still start"
        );
    }

    #[test]
    fn a_real_child_stops_on_a_port_and_continues_with_the_value_delivered() {
        let inlet =
            std::env::temp_dir().join(format!("kaos-visual-inlet-e2e-{}", std::process::id()));
        let _ = std::fs::remove_file(&inlet);
        let reason = kaos_workspace::rebis_inlet::await_reason("topic");
        let script = format!(
            "printf '{}{reason}\\n'; kill -STOP $$; cat \"$KAOS_REBIS_INLET\"",
            kaos_agent::pause::PAUSED_MARKER
        );
        let job = Job::spawn(
            1,
            Launch {
                program: PathBuf::from("sh"),
                args: vec!["-c".to_string(), script],
                cwd: std::env::current_dir().expect("cwd"),
                env: vec![(
                    kaos_workspace::rebis_inlet::INLET_PATH_ENV.to_string(),
                    inlet.display().to_string(),
                )],
                stdin: None,
                process_group: true,
            },
        )
        .expect("spawn");

        // Wait for the stop to be announced.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        let mut port = None;
        while Instant::now() < deadline && port.is_none() {
            for event in job.drain() {
                if let Event::Line(line) = event {
                    if let Some(reason) = kaos_agent::pause::marker_reason(&line) {
                        port =
                            kaos_workspace::rebis_inlet::awaited_port(reason).map(str::to_string);
                    }
                    seen.push(line);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            port.as_deref(),
            Some("topic"),
            "the child announced its wait: {seen:?}"
        );

        // The value goes in first; only then is the child woken.
        kaos_workspace::rebis_inlet::deliver(&inlet, "topic", "delivered value").expect("deliver");
        assert!(job.signal("-CONT"), "the child must accept the resume");

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut echoed = false;
        while Instant::now() < deadline && !echoed {
            for event in job.drain() {
                if let Event::Line(line) = event {
                    echoed |= line.contains("delivered value");
                    seen.push(line);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            echoed,
            "the woken child read the value from its inlet: {seen:?}"
        );
        let _ = std::fs::remove_file(&inlet);
    }

    #[test]
    fn the_pause_marker_becomes_a_waiting_run_and_never_reaches_the_output() {
        // The marker is the child's private protocol. Left in the stream it
        // would be shown to the reader as line noise AND the run would look busy
        // rather than waiting, so the input box would never appear.
        let mut desk = Desk::default();
        let id = desk.submit("\"work\"".to_string(), None, Path::new("."), None);
        let reason = kaos_workspace::rebis_inlet::await_reason("topic");
        let line = format!("{}{reason}", kaos_agent::pause::PAUSED_MARKER);

        let run = desk.runs.iter_mut().find(|run| run.id == id).expect("run");
        match kaos_agent::pause::marker_reason(&line) {
            Some(reason) => pause_clock(run, reason),
            None => panic!("the marker must be recognised"),
        }

        let run = &desk.runs[0];
        assert_eq!(run.awaiting_port(), Some("topic"));
        assert!(
            !run.output
                .iter()
                .any(|line| line.contains(kaos_agent::pause::PAUSED_MARKER)),
            "the marker is consumed, not shown: {:?}",
            run.output
        );
    }

    #[test]
    fn a_pause_that_is_not_an_await_offers_no_input_box() {
        // Runs also pause for transient provider errors and by hand. Those are
        // waiting for something other than a person and cannot be answered.
        let mut desk = Desk::default();
        let id = desk.submit("\"work\"".to_string(), None, Path::new("."), None);
        let run = desk.runs.iter_mut().find(|run| run.id == id).expect("run");
        pause_clock(run, "rate limited · retrying");
        assert_eq!(desk.runs[0].awaiting_port(), None);
    }

    #[test]
    fn output_clears_a_stale_provider_pause() {
        let mut run = Run::from_parts(1, "\"work\"", "", Vec::new());
        pause_clock(&mut run, "ollama http: network error");
        clear_recovered_provider_pause(&mut run);
        assert!(!run.paused);
        assert_eq!(run.pause_reason, None);
        assert!(run.output.iter().any(|line| line.contains("recovered")));
    }

    #[test]
    fn delivering_input_writes_the_value_for_the_port_and_clears_the_wait() {
        // The value must be in the file BEFORE the child is resumed, or it wakes,
        // finds nothing, and parks again.
        let (mut desk, id, inlet) = desk_awaiting_input("topic");
        // Report the reason rather than the line. `deliver_input` has five ways to answer
        // false and the bare assertion named none of them, which is why this failing
        // about one run in four went undiagnosed: `paused`, the pause reason, the inlet
        // path, the write, or the wake.
        let run = desk.runs.iter().find(|run| run.id == id).expect("run");
        let state = format!(
            "paused={} reason={:?} port={:?} inlet={:?}",
            run.paused,
            run.pause_reason,
            run.awaiting_port(),
            run.inlet_path
        );
        assert!(
            desk.deliver_input(id, "the Rebis input port"),
            "delivery refused — {state}; notice: {:?}",
            desk.notice
        );

        // Written in the protocol's shape: the port names itself on line one.
        let written = std::fs::read_to_string(&inlet).expect("delivery file");
        assert_eq!(written, "topic\nthe Rebis input port");
        // And it is what the child would take for that port, and only that port.
        assert_eq!(
            kaos_workspace::rebis_inlet::take_input(&inlet, "other"),
            None,
            "another port must not consume this delivery"
        );
        assert_eq!(
            kaos_workspace::rebis_inlet::take_input(&inlet, "topic").as_deref(),
            Some("the Rebis input port")
        );

        let run = &desk.runs[0];
        assert!(!run.paused, "the run is no longer waiting");
        assert_eq!(run.awaiting_port(), None);
        assert!(
            run.input_draft.is_empty(),
            "the box is emptied after sending"
        );
        assert!(
            run.output.iter().any(|line| line.contains("topic ←")),
            "the delivery is recorded on the run: {:?}",
            run.output
        );
        let _ = std::fs::remove_file(&inlet);
    }

    #[test]
    fn a_run_that_is_not_waiting_refuses_a_delivery() {
        let mut desk = Desk::default();
        let id = desk.submit("\"work\"".to_string(), None, Path::new("."), None);
        assert!(!desk.deliver_input(id, "unasked for"));
        assert!(desk.notice.is_some(), "the refusal says why");
        assert!(!desk.deliver_input(id + 999, "no such run"));
    }

    #[test]
    fn serial_runs_queue_while_parallel_runs_are_independent() {
        let mut desk = Desk::default();
        desk.mode = Mode::Direct;
        desk.authority_remembered = false;
        let first = desk.submit(
            "\"one\"".to_string(),
            Some(Lane::Serial),
            Path::new("."),
            None,
        );
        let second = desk.submit(
            "\"two\"".to_string(),
            Some(Lane::Serial),
            Path::new("."),
            None,
        );
        let parallel = desk.submit(
            "\"three\"".to_string(),
            Some(Lane::Parallel),
            Path::new("."),
            None,
        );
        assert_eq!(desk.runs[0].id, first);
        assert_eq!(desk.runs[0].state, State::AwaitingPermission);
        assert_eq!(desk.runs[1].id, second);
        assert_eq!(desk.runs[2].id, parallel);
    }

    #[test]
    fn denial_is_terminal_and_removable() {
        let mut desk = Desk::default();
        desk.mode = Mode::Direct;
        let id = desk.submit("\"work\"".to_string(), None, Path::new("."), None);
        desk.deny_selected();
        assert_eq!(desk.selected, Some(id));
        assert_eq!(desk.selected_run().unwrap().state, State::Cancelled);
        desk.remove_selected();
        assert!(desk.runs.is_empty());
    }

    /// Every timer in Kaos reads `HH:MM:SS`, so two of them can be compared
    /// without first working out which units each one is in.
    #[test]
    fn elapsed_timer_reads_as_a_clock() {
        let mut desk = Desk::default();
        desk.mode = Mode::Direct;
        let id = desk.submit("\"work\"".to_string(), None, Path::new("."), None);
        let run = desk.runs.iter().find(|run| run.id == id).unwrap();
        let shown = run.timer();
        assert_eq!(shown.chars().filter(|c| *c == ':').count(), 2, "{shown}");
        assert!(!shown.contains('.'), "no sub-second digit: {shown}");
        assert_eq!(shown.len(), 8, "{shown}");
    }
}

#[cfg(test)]
mod nesting_tests {
    use super::*;

    #[test]
    fn a_run_queued_under_another_is_drawn_beneath_it() {
        let mut runs = Desk::default();
        let cwd = std::path::Path::new(".");
        let parent = runs.submit("(\"root\")".into(), None, cwd, None);
        let parent_lineage = runs
            .runs
            .iter()
            .find(|run| run.id == parent)
            .map(|run| run.lineage)
            .unwrap();
        assert!(!parent_lineage.nested(), "a queued run starts at the root");

        let child = runs.queue_under(
            "(\"branch\")".into(),
            None,
            Lineage::under(parent, parent_lineage),
            cwd,
            None,
        );
        let child_lineage = runs
            .runs
            .iter()
            .find(|run| run.id == child)
            .map(|run| run.lineage)
            .unwrap();
        assert_eq!(child_lineage.parent, Some(parent));
        assert_eq!(child_lineage.depth, 1);

        // And the list draws the child under its parent, one step in — the same
        // ordering the terminal uses, from the same shared function.
        let shape = kaos_core::run_model::tree_order(
            &runs
                .runs
                .iter()
                .map(|run| (run.id, run.lineage.parent))
                .collect::<Vec<_>>(),
        );
        assert_eq!(shape, vec![(0, parent), (1, child)], "{shape:?}");
    }

    #[test]
    fn a_request_from_a_child_becomes_a_run_beneath_it() {
        let mut runs = Desk::default();
        let cwd = std::path::Path::new(".");
        let parent = runs.submit("(\"root\")".into(), None, cwd, None);

        // Stand in for the child process: give the run a sidecar and write to
        // it exactly as the conductor would from inside the child.
        let path =
            std::env::temp_dir().join(format!("kaos-nest-test-{}-{parent}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        if let Some(run) = runs.runs.iter_mut().find(|run| run.id == parent) {
            run.nest_path = Some(path.clone());
        }
        kaos_core::nest::request(&path, "answer the comments", "(\"reply\")").unwrap();
        kaos_core::nest::request(&path, "make the changes", "(\"edit\")").unwrap();

        assert!(runs.open_requested_runs(cwd), "the requests opened runs");
        let shape = kaos_core::run_model::tree_order(
            &runs
                .runs
                .iter()
                .map(|run| (run.id, run.lineage.parent))
                .collect::<Vec<_>>(),
        );
        assert_eq!(shape.len(), 3, "{shape:?}");
        assert_eq!(shape[0], (0, parent));
        assert!(shape[1..].iter().all(|(depth, _)| *depth == 1), "{shape:?}");
        // In the order they were asked for, carrying the programs as written.
        let sources = runs
            .runs
            .iter()
            .filter(|run| run.lineage.parent == Some(parent))
            .map(|run| run.source.clone())
            .collect::<Vec<_>>();
        assert_eq!(sources, vec!["(\"reply\")", "(\"edit\")"]);
        // Draining is once only: a second poll opens nothing further.
        assert!(!runs.open_requested_runs(cwd), "a request opened twice");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn nesting_stops_before_it_runs_away() {
        // Depth is bounded by the shared model, so neither frontend has to
        // remember to check it.
        let mut lineage = Lineage::root();
        for _ in 0..kaos_core::run_model::MAX_NESTING * 2 {
            if !lineage.may_nest() {
                break;
            }
            lineage = Lineage::under(1, lineage);
        }
        assert!(!lineage.may_nest());
        assert!(lineage.depth < kaos_core::run_model::MAX_NESTING);
    }
}
