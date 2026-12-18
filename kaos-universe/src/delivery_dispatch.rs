//! Carrying out charged work: the half of the rite after the fact.
//!
//! A charge that lands writes `charged` into the chronicle and — until now —
//! stopped there. The message sat in a queue that nothing but an open window
//! ever drained, and a being charged by a ritual, by a proclamation or
//! through a background host stayed charged on paper and silent in fact. This
//! module is the rest of the rite: it takes the charge itself as its work,
//! resolves the mind the being is attuned to, and asks the model for the turn.
//!
//! The model call goes through [`kaos_agent::provider::Spec`], the same model
//! resolution every other surface uses — so an `openrouter:…` attunement is
//! sent to OpenRouter with the machine's `OPENROUTER_API_KEY`, and nothing
//! here knows a provider by name. A being attuned to nothing
//! inherits its God's mind; a God attuned to nothing takes the machine's
//! configured one, and only a mind that can actually be asked is asked.
//!
//! Everything is written back to the same chronicle the charge came from:
//! `dispatched` when the model is asked, `answered` with the model's words
//! when it replies, `failed` when it does not. The chronicle stays the one
//! record of what happened, and a dispatch that cost money is in it whether
//! it succeeded or not.

use crate::chronicle::{Chronicle, Fact};
use crate::cosmos::Cosmos;
use crate::universes::{Registry, Universe};
use serde_json::json;

/// How many characters of an answer a chronicle fact keeps. A fact is one
/// line a person `grep`s, not a transcript: the head is what reading the
/// record wants, and the whole answer lives in the transcript beside the being.
pub const EXCERPT_CHARS: usize = 600;

/// What one dispatch did.
#[derive(Debug, Clone)]
pub struct Dispatch {
    pub god: String,
    pub being: String,
    /// The mind the charge was taken to, as resolved.
    pub model: String,
    /// The charge the model was asked about.
    pub message: String,
    /// What the model answered, when it answered.
    pub answer: Result<String, String>,
}

impl Dispatch {
    /// Whether the model was asked and said something.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.answer.is_ok()
    }
}

/// The assignment a being acts on, and the mind it acts with.
///
/// `task` is the being's standing objective — what it is for. `message` is
/// what it was just charged with — what to do now. `model` is resolved
/// already: the being's own attunement, else its God's, else the machine's.
#[derive(Clone)]
struct Assignment {
    task: String,
    /// "program" when the being is animated by a Rebis program (its task).
    role: String,
    message: String,
    model: String,
    being_name: String,
    god_name: String,
    cwd: std::path::PathBuf,
    root: std::path::PathBuf,
    id: u64,
    /// The hint shots its universe grants it; see [`crate::hints`].
    hints: Option<crate::hints::Grant>,
    /// Its direct reports: (name, status, queued charges).
    team: Vec<(String, String, usize)>,
    /// The beings it is yoked with: a yoke is a promise they speak directly.
    peers: Vec<String>,
    /// Its place in the Pleroma when it is a God's Power: steward, or who
    /// its steward is. See [`crate::steward::doctrine`].
    pleroma: Option<String>,
    /// Its rung on the turn ladder: its soft clock and its tier.
    kind: crate::turn_ladder::TurnKind,
}

impl Assignment {
    /// The system prompt of a dispatched being: who it is, what it is for, and
    /// the one instruction that keeps a charged worker honest about its limits.
    fn system(&self) -> String {
        let mut text = format!(
            "You are {}, a being of the God {} in a Kaos Aeon.\n",
            self.being_name, self.god_name
        );
        if self.task.trim().is_empty() {
            text.push_str(
                "You have no standing objective; the charge you were given is your whole \
                 assignment.\n",
            );
        } else {
            text.push_str(&format!("\nYOUR OBJECTIVE\n{}\n", self.task.trim()));
        }
        if !self.team.is_empty() {
            // A manager given the same "carry out the charge" as a worker did
            // the work itself: observed live, a Power enthroned beside a
            // Fixer, a Tester and a Scribe fixed, tested and wrote the
            // changelog in its own first turn, leaving all three nothing.
            let members = self
                .team
                .iter()
                .map(|(name, status, queued)| {
                    if *queued > 0 {
                        format!("{name} ({status}, {queued} queued)")
                    } else {
                        format!("{name} ({status})")
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            text.push_str(&format!(
                "\nYOU LEAD A TEAM: {members}. You manage; they do the work. Hand each piece of the charge to the member suited to it with bash `kaos pleroma send \"{god}/MEMBER\" \"BRIEF\" --from \"{god}/{me}\"`, where MEMBER is the member's name and BRIEF is your own words: the goal, where, and how to check it is done; work already queued for a member runs on its own, so do not repeat it. Do not do a member's task yourself. Use your own tools only to check what they report. End your turn once the work is handed out: their reports arrive as later turns, and you answer the charge from their evidence.\n",
                god = self.god_name,
                me = self.being_name,
            ));
        }
        if !self.peers.is_empty() {
            // A yoke in a window is a channel the workers use; run headless,
            // a being was never told it had one. Observed: a yoked Fixer
            // reported only upward, and the Chronicler it was joined to wrote
            // the changelog without hearing what changed.
            text.push_str(&format!(
                "\nYOKED WITH: {peers}. You are joined so you speak directly: when your work produces something they need (what you changed, what you found, what is ready for them), tell them yourself before you finish, with bash `kaos pleroma send \"{god}/PEER\" \"MESSAGE\" --from \"{god}/{me}\"`, where PEER is their name and MESSAGE is what they need in your own words, and say in your answer that you did.\n",
                peers = self.peers.join(", "),
                god = self.god_name,
                me = self.being_name,
            ));
        }
        if let Some(pleroma) = &self.pleroma {
            text.push_str(pleroma);
        }
        if let Some(store) = self.root.parent() {
            text.push_str(&crate::dominion::doctrine(
                store,
                &self
                    .root
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                &if self.id == 0 {
                    "0".to_string()
                } else {
                    self.being_name.clone()
                },
            ));
        }
        // Outside a plane, a being knows when to work in one.
        if crate::plane::current().is_none() {
            text.push_str(crate::plane::DOCTRINE);
        }
        text.push_str(
            "\nEVERYTHING IS CONNECTED: you can reach any being in any Archon, Aeon or Pleroma with bash `kaos pleroma send \"Archon/Angel\" \"message\" --from \"<your Archon>/<your name>\"` (an Archon alone reaches its Power). Use it to hand findings to whoever can use them or to ask another court for what only it knows; replies arrive as later turns, so do not wait or poll, and do not send acknowledgements.\n",
        );
        text.push_str(&format!(
            "\nYou have a full Kaos tool runtime. Carry out the charge, inspect files, edit and test as needed, and verify the result. Your workspace is {}. Prior work and agent context are under {}. Read relevant history before resuming. Do not rewrite live workspace.json: change the Pleroma by casting as yourself (above). Report concrete evidence and any remaining blockers.\n",
            self.cwd.display(), self.root.join("context").display(),
        ));
        if kaos_agent::inference::full_machine_access() {
            let parent = self.cwd.parent().unwrap_or(&self.cwd);
            text.push_str(&format!(
                "\nLIVE GLOBAL AUTHORITY: Full machine access is ON. You may read, create and edit absolute paths anywhere the host user can access, use shell commands, and request passwordless elevation. This live state supersedes every older read-only or sandbox claim in the conversation. The current write probes say workspace={} and parent {}={}. Verify a specific target with tools before calling it blocked; an absent requested directory is something you may create, not evidence that storage is unavailable.\n",
                if writable_now(&self.cwd) { "writable" } else { "not writable" },
                parent.display(),
                if writable_now(parent) { "writable" } else { "not writable" },
            ));
        }
        if system_teaches_framework(self) {
            // Beings animated by a Rebis program think in the framework, and
            // a God's own agent casts for its court: the whole text.
            text.push_str(&format!("\n{}\n", crate::library::guide()));
        } else {
            // Every plain worker — watcher, routine, review or build — reads
            // reports and runs tools; the rites it may cast are in the
            // compact core, and `kaos pleroma guide` reaches the whole
            // framework on the rare turn that needs one.
            text.push_str(&format!("\n{}\n", crate::library::worker_core()));
        }
        text
    }

    /// The charged message itself.
    fn user(&self) -> String {
        let history = std::fs::read_to_string(
            self.root
                .join("sessions")
                .join(format!("{}.session", self.id)),
        )
        .ok()
        .and_then(|s| kaos_core::sessions::Session::decode(&s).ok())
        .map(|session| {
            let budget = kaos_agent::provider::Spec::parse(&self.model)
                .conversation_budget(self.message.len())
                .history_bytes;
            kaos_core::tiers::tiered_within_store_query(
                &self.root.join("sessions"),
                &session.id,
                &session.turns,
                "",
                &self.message,
                "direct",
                budget,
            )
            .joined()
        })
        .unwrap_or_default();
        format!(
            "PRIOR CONVERSATION\n{history}\nTHE CHARGE\n{}\n\nAnswer the charge.",
            self.message.trim()
        )
    }
}

/// Does this dispatched being's system prompt carry the full framework?
/// The predicate the guide split turns on: Rebis-program beings think in
/// rites and a God's agent-0 casts for its court, so they keep the whole
/// text; every plain worker gets [`crate::library::worker_core`].
fn system_teaches_framework(a: &Assignment) -> bool {
    a.role == "program" || a.id == 0
}

fn writable_now(dir: &std::path::Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(
        ".kaos-write-probe-{}-{}",
        std::process::id(),
        crate::stamp()
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(file) => {
            drop(file);
            std::fs::remove_file(probe).is_ok()
        }
        Err(_) => false,
    }
}

fn stale_permission_claim(message: &str, _steps: &[kaos_agent::conductor::Step]) -> Option<String> {
    if !kaos_agent::inference::full_machine_access() {
        return None;
    }
    let text = message.to_lowercase();
    let stale = text.contains("read-only")
        || text.contains("read only")
        || text.contains("not writable")
        || text.contains("no write access")
        || text.contains("cannot write");
    let cwd = std::env::current_dir().ok()?;
    let parent = cwd.parent().unwrap_or(&cwd);
    if stale && writable_now(&cwd) && writable_now(parent) {
        Some(format!(
            "That blocker contradicts the live global authority and write probes: {} and {} are writable now. Full machine access permits absolute paths outside the starting workspace. Use your tools to create or edit the requested target and continue the charge; do not repeat an older read-only claim.",
            cwd.display(), parent.display()
        ))
    } else {
        None
    }
}

/// Resolve a being's assignment from the snapshot: its standing task, its
/// charge, and the mind it is attuned to — its own, else its God's, else this
/// machine's configured mind.
fn assignment(cosmos: &Cosmos, god_id: &str, being_id: &str, message: &str) -> Option<Assignment> {
    let god = cosmos.gods.iter().find(|god| god.id == god_id)?;
    let being = god.being(being_id)?;
    // Watchers and routine turns run on the cheap tier when one is bound
    // and the being is not attuned to a mind of its own.
    let kind = crate::turn_ladder::TurnKind::of(
        &being.name,
        &being.task,
        god.beings
            .iter()
            .any(|member| member.manager == Some(being.id)),
        being.vigil.is_some(),
        message,
    );
    let model = crate::turn_ladder::mind(
        kind,
        &being.model,
        crate::turn_ladder::cheap_model(),
        || match god.being("0").map(|lord| lord.model.trim()) {
            Some(model) if !model.is_empty() => model.to_string(),
            _ => kaos_agent::provider::global_model(),
        },
    );
    Some(Assignment {
        task: being.task.clone(),
        role: being.role.clone(),
        message: message.to_string(),
        model,
        being_name: being.name.clone(),
        god_name: god.name.clone(),
        cwd: god.cwd.clone(),
        root: god.root.clone(),
        id: being.id,
        hints: None,
        team: god
            .beings
            .iter()
            .filter(|member| member.manager == Some(being.id))
            .map(|member| (member.name.clone(), member.status.clone(), member.queued))
            .collect(),
        peers: god
            .links
            .iter()
            .filter_map(|(a, b)| match (*a == being.id, *b == being.id) {
                (true, _) => Some(*b),
                (_, true) => Some(*a),
                _ => None,
            })
            .filter_map(|id| god.beings.iter().find(|peer| peer.id == id))
            .map(|peer| peer.name.clone())
            .collect(),
        pleroma: god
            .root
            .parent()
            .and_then(|store| crate::steward::doctrine(store, &god.id, being.id)),
        kind,
    })
}

/// Ask the model once, through the one place model resolution lives.
fn consult(model: &str, assignment: &Assignment) -> Result<String, String> {
    let spec = kaos_agent::provider::Spec::parse(model);
    if spec.kind == kaos_agent::provider::Kind::Simulated {
        return Err(format!(
            "the mind {model:?} is offline and nothing was asked — attune the being to a \
             live model with an (attune ...) rite"
        ));
    }
    let timeout_s = kaos_core::config::chat_timeout_s();
    let mut conductor = kaos_agent::conductor::Conductor::for_mind(&assignment.cwd, &spec);
    conductor.memory = Some(kaos_core::recall::Memory::new(
        assignment.root.join("sessions"),
        assignment.id.to_string(),
    ));
    conductor.system_appendix = Some(assignment.system());
    conductor.completion_guard = Some(stale_permission_claim);
    // The host's eviction (the ladder's ceiling, a restarted round) reaches
    // the turn here: the conductor stops at its next action or reply.
    conductor.cancel = cancel_of(&assignment.root, assignment.id);
    conductor.hints = assignment
        .hints
        .as_ref()
        .and_then(|grant| grant.hints(&spec));
    conductor.max_steps = kaos_agent::conductor::steps_for(60, assignment.message.len());
    // Bounded by the host's clock rather than the step ladder's, which let one
    // worker turn run 131 minutes and hold its God and the pass with it.
    // Reaching it asks the mind to finish; one more call and the turn ends.
    conductor.turn_budget = Some(soft_clock(&assignment.root, assignment.kind));
    let headless = assignment.root.join("headless");
    let trace = headless.join(format!("{}.trace", assignment.id));
    // What the being says beside what it ran, so a person following its work
    // reads the same lines as in a chat. Apart from the trace: the trace is the
    // record of actions that decides whether a turn may be replayed, and a
    // line said with nothing run must not read as work done.
    let narration = headless.join(format!("{}.narration", assignment.id));
    let session = conductor.turn(
        &assignment.user(),
        &spec,
        None,
        timeout_s,
        |event| match event {
            kaos_agent::pneuma::Event::Acted(step) => {
                let _ = crate::append_line(
                    &trace,
                    &format!("{}\n{}", step.tool.describe(), step.observation),
                );
            }
            kaos_agent::pneuma::Event::Said(say) => {
                let _ = crate::append_line(&narration, &say.why);
            }
            _ => {}
        },
    );
    session.answer()
}

/// Take a charge that already landed — the fact is in the chronicle — and
/// carry out the rest of the rite: ask the being's model, and record what
/// came back.
///
/// The caller has already decided this charge is this host's to take; see
/// [`take`]. A being that cannot be resolved is recorded once as a failure
/// and dropped, never retried forever by every pass that sees it.
pub fn dispatch(
    cosmos: &Cosmos,
    universe: &Universe,
    god_id: &str,
    being_id: &str,
    message: &str,
) -> Dispatch {
    let chronicle = Chronicle::open(universe);
    let god_name = cosmos
        .gods
        .iter()
        .find(|god| god.id == god_id)
        .map(|god| god.name.clone())
        .unwrap_or_else(|| god_id.to_string());
    let bare = Dispatch {
        god: god_name,
        being: being_id.to_string(),
        model: String::new(),
        message: message.to_string(),
        answer: Err("the being could not be resolved".into()),
    };
    let Some(mut assignment) = assignment(cosmos, god_id, being_id, message) else {
        remember(&chronicle, universe, &bare, "dispatched", "no such being");
        return bare;
    };
    // Workers work the puzzle; the God itself delegates it, as it does in the
    // workspace, so only a worker is handed the universe's hint shots.
    if assignment.id != 0 {
        assignment.hints = crate::hints::binding(universe, god_id);
    }
    let dispatched = Dispatch {
        model: assignment.model.clone(),
        ..bare
    };
    // §03: capacity is reserved before anything is asked of a model — the
    // lease and the idempotency key assigned, and the request, its
    // authorization and the dispatch persisted beside it. A journal that
    // cannot take the records stops the dispatch: the protocol is the
    // host's law, not advice, and an unrecordable charge does not run.
    let mut protocol = match crate::host::dispatch_protocol::DispatchProtocol::open(universe) {
        Ok(protocol) => protocol,
        Err(error) => {
            let refused = Dispatch {
                answer: Err(format!("the dispatch protocol could not be opened: {error}")),
                ..dispatched
            };
            remember(&chronicle, universe, &refused, "failed", "no record could be written");
            return refused;
        }
    };
    let scope = format!("court/{}", god_id);
    let input_digest = crate::host::dispatch_protocol::dispatch_input_digest(&format!(
        "{}\u{0}{}\u{0}{}",
        god_id, being_id, message
    ));
    // The host bound of 8 attempts applies per charge, not per being: the
    // operation id carries the charge digest so a being re-issued the same
    // charge starts at attempt 1, while retries of one charge keep counting
    // against their own id. An id keyed on the being alone made every fresh
    // charge after a failure inherit its attempts until the bound refused
    // everything the being was offered.
    let operation_id = format!("dispatch/{}/{}", assignment.id, input_digest);
    let reserved = match protocol.reserve(
        &operation_id,
        "host-pass",
        &scope,
        "dispatch.charge",
        serde_json::json!({"god": god_id, "being": being_id, "charge": message}),
        &format!("god/{}", god_id),
        &input_digest,
        crate::host::dispatch_protocol::now_ms() + crate::host::dispatch_protocol::HOST_TURN_MS,
    ) {
        Ok(reserved) => reserved,
        Err(error) => {
            let refused = Dispatch {
                answer: Err(format!("the dispatch was refused by the protocol: {error}")),
                ..dispatched
            };
            remember(&chronicle, universe, &refused, "failed", "the dispatch was refused");
            return refused;
        }
    };
    remember(
        &chronicle,
        universe,
        &dispatched,
        "dispatched",
        "asked the model",
    );
    let perform = || {
        if assignment.role == "program" {
            crate::theurgy::perform_being(
                cosmos,
                universe,
                god_id,
                &assignment.being_name,
                &assignment.task,
                &assignment.message,
                &assignment.model,
            )
            .map(|(answer, _)| answer)
        } else {
            // The being's mind could not answer: a model name that does not
            // exist, a provider with no key, or a wire that stalled mid-turn
            // (`bad json: timed out reading response`). The charge is
            // answered on another mind — its God's, else the machine's —
            // told what already ran, instead of failing the being, which is
            // how whole courts stopped one unreachable model at a time and
            // how finished tool work was lost to a replay. The chronicle says
            // which mind answered.
            // One trace per turn, not per mind asked: an alternate's attempt
            // appends to it, so what the stalled one ran stays on the record
            // that decides whether the turn may be replayed.
            crate::atomic_write(
                &assignment
                    .root
                    .join("headless")
                    .join(format!("{}.trace", assignment.id)),
                "",
            )?;
            crate::atomic_write(
                &assignment
                    .root
                    .join("headless")
                    .join(format!("{}.narration", assignment.id)),
                "",
            )?;
            let alternates = alternate_minds(cosmos, god_id, &assignment.model);
            answer_with_fallback(
                &assignment.model,
                &alternates,
                |model| {
                    if model == assignment.model {
                        consult(model, &assignment)
                    } else {
                        let trace = std::fs::read_to_string(
                            assignment
                                .root
                                .join("headless")
                                .join(format!("{}.trace", assignment.id)),
                        )
                        .unwrap_or_default();
                        consult(
                            model,
                            &Assignment {
                                model: model.to_string(),
                                message: charge_for_alternate(&assignment.message, &trace),
                                ..assignment.clone()
                            },
                        )
                    }
                },
                |failed, error, fallback| {
                    remember(
                        &chronicle,
                        universe,
                        &dispatched,
                        "rerouted",
                        &format!(
                            "{failed} could not answer ({}); answering on {fallback}",
                            error.trim()
                        ),
                    );
                },
            )
        }
    };
    // §08 renewal: before the long turn, the lease is extended so the
    // capacity reserved at dispatch stays held by this attempt. A renewal
    // that cannot be recorded is not fatal — the receipt still lands — but
    // it is noted in the answer rather than swallowed.
    let renewed = protocol.renew_lease(&reserved.dispatch.operation_id, reserved.dispatch.attempt);
    // §08 working boundary: the journal event that marks this attempt as
    // working, between the `reserved` event and the receipt. Best-effort
    // like the renewal above — the receipt, not this event, is what a
    // dependent trusts.
    let _ = protocol.begin_work(&reserved.dispatch.operation_id, reserved.dispatch.attempt);
    let mut answer = match universe.root.parent() {
        Some(registry) => kaos_agent::inference::in_scope(registry, perform),
        None => perform(),
    };
    if let Err(error) = renewed {
        answer = answer.map_err(|e| format!("{e}; lease renewal unrecorded: {error}"));
    }
    // §08 step 4: the receipt is committed before anything downstream —
    // dependent cells, the chronicle fold, the caller — sees the answer. A
    // receipt that cannot be written turns the answer into a failure: an
    // unproven dispatch is a failed dispatch, never a silent success.
    let working_ms = crate::host::dispatch_protocol::now_ms().saturating_sub(reserved.started_ms);
    let answer = match protocol.commit_receipt(
        &reserved.dispatch.operation_id,
        reserved.dispatch.attempt,
        &answer,
        reserved.started_ms,
        working_ms,
    ) {
        Ok(()) => answer,
        Err(error) => Err(format!("the receipt could not be committed: {error}")),
    };
    if let Ok(text) = &answer {
        // The chronicle fact keeps only a head — a fact is one line a person
        // greps, not a transcript. The whole answer goes beside the God it
        // worked in, one file per dispatch, so a charge that asks for a rite
        // or a plan keeps its full text where the next turn can find it.
        let dir = universe.answers_dir();
        let _ = std::fs::create_dir_all(&dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default();
        let _ = std::fs::write(
            dir.join(format!("{}-{stamp}.answer", being_id.replace('/', "-"))),
            format!(
                "god: {}\nbeing: {}\nmodel: {}\ncharge: {}\n\n{}",
                dispatched.god, being_id, assignment.model, message, text
            ),
        );
    }
    remember(
        &chronicle,
        universe,
        &dispatched,
        match &answer {
            Ok(_) => "answered",
            Err(_) => "failed",
        },
        match &answer {
            Ok(text) => text,
            Err(error) => error,
        },
    );
    Dispatch {
        answer,
        ..dispatched
    }
}

/// Write one fact about a dispatch. The subject is the being, the object its
/// God, the verb says which half of the rite happened, and the mind —
/// provenance for the answer — rides in the text.
fn remember(
    chronicle: &Chronicle,
    universe: &Universe,
    dispatch: &Dispatch,
    verb: &str,
    outcome: &str,
) {
    let mut text = format!("via {} · {}", dispatch.model, outcome.trim());
    if text.chars().count() > EXCERPT_CHARS {
        text = text.chars().take(EXCERPT_CHARS).collect();
    }
    let fact = Fact::new(&universe.id, &dispatch.being, verb, &dispatch.god, &text);
    let _ = chronicle.remember(&fact);
}

/// Whether a `running` label names a turn actually in flight, using the
/// same rule `workspace::resume` trusts: the label is live only when its
/// `runtime_pid` parses and a process with that pid is alive. A label
/// without a pid — what a crash mid-turn leaves forever — is a stale
/// corpse, not a turn.
fn runtime_pid_alive(agent: &serde_json::Value) -> bool {
    agent["runtime_pid"]
        .as_u64()
        .and_then(|pid| u32::try_from(pid).ok())
        .is_some_and(kaos_core::processes::pid_alive)
}

/// Whether the last headless turn left no evidence of an executed tool.
///
/// The trace is cleared before every dispatch, so an empty trace is the one
/// durable fact that lets a recovery replay a turn without risking a second
/// write. Missing evidence is deliberately not treated as empty evidence.
fn turn_left_no_actions(root: &std::path::Path, id: u64) -> bool {
    std::fs::read_to_string(root.join("headless").join(format!("{id}.trace")))
        .is_ok_and(|trace| trace.trim().is_empty())
}

/// A failed model turn can be replayed when its answer was recorded as a
/// failure and no tool action ran. A failure after an observed tool action is
/// left for a person or manager: repeating an uncertain write is not
/// automatic recovery.
fn replayable_turn(root: &std::path::Path, id: u64, prompt: &str, stale: bool) -> bool {
    if !turn_left_no_actions(root, id) {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(root.join("sessions").join(format!("{id}.session")))
    else {
        return stale;
    };
    let Ok(session) = kaos_core::sessions::Session::decode(&text) else {
        return stale;
    };
    let Some(last_user) = session
        .turns
        .iter()
        .rposition(|turn| turn.role == kaos_core::sessions::Role::User)
    else {
        return stale;
    };
    if session.turns[last_user].text != prompt {
        // No record of this charge exists yet. A stale process may have died
        // before it could append the user turn, so the empty trace is still
        // safe to replay. A failed state, however, needs a matching durable
        // failure rather than a guess.
        return stale;
    }
    match session.turns.get(last_user + 1) {
        Some(turn) if turn.role == kaos_core::sessions::Role::Model => {
            turn.text.starts_with("Turn failed:") && !hopeless_retry(&turn.text)
        }
        _ => stale,
    }
}

fn failed_turn_is_replayable(root: &std::path::Path, id: u64, prompt: &str) -> bool {
    replayable_turn(root, id, prompt, false)
}

/// The turns this process has claimed and not yet settled, by God root and
/// being id. A claim's `running` label carries this process's pid, and this
/// process staying alive says nothing about whether that turn still is.
/// Each entry carries the token of the turn that holds it and the flag that
/// cancels that turn: a turn evicted at its ceiling, or released by a round
/// the host restarted, is told to stop, and its entry goes so the claim reads
/// as nobody's.
type InFlightDispatches = std::collections::BTreeMap<
    (std::path::PathBuf, u64),
    (u64, std::sync::Arc<std::sync::atomic::AtomicBool>),
>;

static IN_FLIGHT: std::sync::Mutex<InFlightDispatches> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Tells one claimed turn from the next on the same being.
static TOKENS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn in_flight() -> std::sync::MutexGuard<'static, InFlightDispatches> {
    IN_FLIGHT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One claimed turn in flight in this process, for as long as it lives —
/// however the turn ends, a panic included.
struct InFlight {
    key: (std::path::PathBuf, u64),
    token: u64,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl InFlight {
    fn enter(root: &std::path::Path, id: u64) -> Self {
        let key = (root.to_path_buf(), id);
        let token = TOKENS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        in_flight().insert(key.clone(), (token, cancel.clone()));
        Self { key, token, cancel }
    }

    /// Whether this turn still holds its claim: nothing evicted or released it.
    fn owns(&self) -> bool {
        in_flight()
            .get(&self.key)
            .is_some_and(|(token, _)| *token == self.token)
    }

    /// Tell the turn to stop at its next chance.
    fn cancel(&self) {
        self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut map = in_flight();
        if map
            .get(&self.key)
            .is_some_and(|(token, _)| *token == self.token)
        {
            map.remove(&self.key);
        }
    }
}

/// The flag that stops the turn in flight for being `id` of the God at
/// `root`, when this process has one: a conductor checks it between actions
/// and after every model reply.
#[must_use]
pub fn cancel_of(
    root: &std::path::Path,
    id: u64,
) -> Option<std::sync::Arc<std::sync::atomic::AtomicBool>> {
    in_flight()
        .get(&(root.to_path_buf(), id))
        .map(|(_, cancel)| cancel.clone())
}

/// Whether a dispatch claim names this process but no turn of this process
/// is behind it: what a turn whose thread died, or whose settle failed,
/// leaves while the host lives on.
fn orphaned_claim(root: &std::path::Path, agent: &serde_json::Value) -> bool {
    agent["runtime_pid"].as_u64() == Some(u64::from(std::process::id()))
        && agent["dispatch_claim"].as_u64().unwrap_or(0) > 0
        && agent["id"]
            .as_u64()
            .is_some_and(|id| !in_flight().contains_key(&(root.to_path_buf(), id)))
}

/// True when a queued charge may not start: a turn actually running (a
/// `running` label with a live pid, and — when the pid is this host's own —
/// a turn this host really has in flight), or a confirmation waiting on its
/// person. A stale `running` label does not count.
fn blocking_status(root: &std::path::Path, agent: &serde_json::Value) -> bool {
    match agent["status"].as_str() {
        Some("awaiting confirmation") => true,
        Some("running") => runtime_pid_alive(agent) && !orphaned_claim(root, agent),
        _ => false,
    }
}

/// How many model turns one dispatch round may spend, across every God it
/// covers, when `KAOS_HOST_CALLS_PER_PASS` does not say. It was a per-God cap
/// of 4 taken serially, which with passes tens of minutes apart left the
/// 123rd charge of one God owed for days.
pub const DEFAULT_CALLS_PER_PASS: usize = 16;

/// The round's budget: `KAOS_HOST_CALLS_PER_PASS`, else
/// [`DEFAULT_CALLS_PER_PASS`].
#[must_use]
pub fn calls_per_pass() -> usize {
    kaos_core::config::positive_number("KAOS_HOST_CALLS_PER_PASS")
        .and_then(|calls| usize::try_from(calls).ok())
        .unwrap_or(DEFAULT_CALLS_PER_PASS)
}

/// The soft clock pinned for turns in the God at `god_root`, if any: the
/// God's own `turn_budget_s` in its workspace, else an operator's
/// `KAOS_AGENT_TURN_BUDGET_S`, else the host-wide `KAOS_HOST_TURN_BUDGET_S`.
/// A `0` pins nothing.
#[must_use]
pub fn host_turn_budget(god_root: &std::path::Path) -> Option<std::time::Duration> {
    std::fs::read_to_string(god_root.join("workspace.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|state| state["turn_budget_s"].as_u64())
        .filter(|seconds| *seconds > 0)
        .or_else(|| kaos_core::config::positive_number("KAOS_AGENT_TURN_BUDGET_S"))
        .or_else(|| kaos_core::config::positive_number("KAOS_HOST_TURN_BUDGET_S"))
        .map(std::time::Duration::from_secs)
}

/// The soft clock a `kind` turn in the God at `god_root` runs under: a pin
/// when there is one, else its rung on the ladder less the grace, so the
/// mind is told to finish before the hard wall evicts it. It was a flat four
/// minutes, which cut 126 of 179 overnight answers short (2026-10-09) —
/// courts spent each turn re-verifying and never handed anything out.
#[must_use]
pub fn soft_clock(
    god_root: &std::path::Path,
    kind: crate::turn_ladder::TurnKind,
) -> std::time::Duration {
    host_turn_budget(god_root).unwrap_or_else(|| {
        crate::turn_ladder::ceiling(god_root, kind, None)
            .saturating_sub(crate::turn_ladder::GRACE)
            .max(std::time::Duration::from_secs(60))
    })
}

/// How many letters and reports at the head of a deep queue one turn takes
/// together, when `KAOS_HOST_DRAIN_BATCH` does not say. A manager a day
/// behind held 155 of them and was handed one a turn, so the real work
/// queued behind them waited on a hundred turns of correspondence.
pub const DEFAULT_DRAIN_BATCH: usize = 8;

/// How deep a queue is before its head's correspondence is taken together.
/// A shallow queue keeps one item a turn.
const DRAIN_DEPTH: usize = 8;

/// The most text one drained batch hands a turn: letters are bounded, but a
/// batch of the longest of them must still fit a turn's context.
const DRAIN_BYTES: usize = 48_000;

fn drain_batch() -> usize {
    kaos_core::config::positive_number("KAOS_HOST_DRAIN_BATCH")
        .and_then(|count| usize::try_from(count).ok())
        .unwrap_or(DEFAULT_DRAIN_BATCH)
}

/// Whether a queued item is correspondence — a peer's letter or a worker's
/// report — rather than a charge somebody gave this being directly.
fn correspondence(item: &str) -> bool {
    item.starts_with("MESSAGE from ") || item.starts_with("REPORT FROM ")
}

/// Whether the being's next batch was pushed: an operator's explicit order
/// for its next turn, which nothing here reorders or resizes.
fn pushed(agent: &serde_json::Value) -> bool {
    agent["queue_batch"].as_u64().unwrap_or(0) > 0 || agent["batch_next_turn"] == true
}

/// How many items from the head of a being's queue its next turn takes: a
/// pushed batch as pushed; else, in a deep queue, the run of plain
/// correspondence at the head up to [`drain_batch`] items and
/// [`DRAIN_BYTES`]; else one.
fn planned_batch(agent: &serde_json::Value) -> usize {
    if pushed(agent) {
        return crate::task_queue::saved_batch(agent);
    }
    let queue = agent["queue"].as_array().map_or(&[][..], Vec::as_slice);
    if queue.len() < DRAIN_DEPTH {
        return queue.len().min(1);
    }
    let mut bytes = 0;
    let mut count = 0;
    for text in queue
        .iter()
        .take(drain_batch())
        .map_while(serde_json::Value::as_str)
    {
        if !correspondence(text)
            || urgency(text) < 2
            || count > 0 && bytes + text.len() > DRAIN_BYTES
        {
            break;
        }
        bytes += text.len();
        count += 1;
    }
    count.max(1)
}

/// How urgent one queued item is: `0` carries a `priority: high` line, `1`
/// answers the person or Abraxas or is a charge given directly rather than
/// correspondence, `2` is every other letter and report. Lower goes first.
fn urgency(item: &str) -> u8 {
    if item
        .lines()
        .any(|line| {
            line.trim_start()
                .get(.."priority: high".len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("priority: high"))
        })
        // Wanted now, in parallel, or waited on: never behind the backlog.
        || crate::plane::when(item, crate::plane::Court::default()) == Some(crate::plane::Use::Now)
        || item.contains("MESSAGE from the person")
    {
        0
    } else if item.contains("MESSAGE from Abraxas") || !correspondence(item) {
        1
    } else {
        2
    }
}

/// The most urgent item a being holds; a being marked `"priority": "high"` in
/// its workspace makes all of its work high.
fn being_urgency(agent: &serde_json::Value) -> u8 {
    match agent["priority"].as_str() {
        Some("high") | Some("urgent") => return 0,
        Some("low") | Some("background") => return 3,
        _ => {}
    }
    agent["queue"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(urgency)
        .min()
        .unwrap_or(2)
}

/// The person has a separate inference priority even when another job
/// carries an explicit high priority or the same urgency in the round.
fn inference_priority(message: &str, rank: u8) -> kaos_agent::inference::Priority {
    use kaos_agent::inference::Priority;
    if message.contains("MESSAGE from the person") {
        Priority::Interactive
    } else if rank == 0 || message.contains("MESSAGE from Abraxas") {
        Priority::High
    } else if rank == 3 {
        Priority::Background
    } else {
        Priority::Normal
    }
}

/// Bring a being's urgent items to the front of its queue, in their order, so
/// the next peek takes them. A pushed batch is left as pushed: reordering
/// under it silently undid the lever, and its urgent items go next. The
/// caller holds the God's lock.
fn promote(root: &std::path::Path, being: &str) {
    let path = root.join("workspace.json");
    let Some(mut state) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return;
    };
    let Some(agent) = state["agents"].as_array_mut().and_then(|agents| {
        agents
            .iter_mut()
            .find(|agent| agent["id"].as_u64().map(|id| id.to_string()).as_deref() == Some(being))
    }) else {
        return;
    };
    if pushed(agent) {
        return;
    }
    let Some(queue) = agent["queue"].as_array_mut() else {
        return;
    };
    // Most queues are already ordered. Avoid copying entire messages and
    // scanning them again at every comparison in a stable sort.
    let ranks: Vec<_> = queue
        .iter()
        .map(|item| item.as_str().map_or(2, urgency))
        .collect();
    if ranks.is_sorted() {
        return;
    }
    let mut ranked: Vec<_> = ranks.into_iter().zip(std::mem::take(queue)).collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    *queue = ranked.into_iter().map(|(_, item)| item).collect();
    let _ = crate::atomic_write(&path, &state.to_string());
}

/// Validate the configured gate before spending a turn. Check the balance
/// at each claim, even in a long pass. No plugin means no credit file I/O.
fn check_budget(
    store: &std::path::Path,
    gate: &Result<Option<crate::plugins::ChargeGate>, String>,
    message: &str,
) -> Result<(), String> {
    use crate::plugins::Gate;
    let Some(gate) = gate.as_ref().map_err(Clone::clone)? else {
        return Ok(());
    };
    let remaining = gate.balance(store)?;
    match gate.evaluate(message, remaining)? {
        Gate::Allow => Ok(()),
        Gate::PlanOnly if urgency(message) <= 1 => Ok(()),
        denied => Err(format!(
            "{}{} (plugin {})",
            denied.word(),
            remaining.map(|c| format!(" at {c}c remaining")).unwrap_or_default(),
            gate.name()
        )),
    }
}

/// One dispatch round's turns, shared by every God's thread in it.
///
/// Round-robin across Gods: no God takes its second turn of the round while
/// another God still holding work has not been offered its first. Gods with a
/// `priority: high` item go ahead of every normal turn. The round spends at
/// most its budget.
struct Rounds {
    state: std::sync::Mutex<RoundState>,
    turn: std::sync::Condvar,
}

struct RoundState {
    budget: usize,
    /// The budget a round starts with, for rolling over in place.
    full: usize,
    taken: std::collections::BTreeMap<String, usize>,
    owing: std::collections::BTreeSet<String>,
    urgent: std::collections::BTreeSet<String>,
    /// Turns in flight across every God, and how many of them are slow.
    running: usize,
    slow: usize,
    /// The most turns in flight at once across every God.
    max_in_flight: usize,
}

impl Rounds {
    fn bounded(
        budget: usize,
        max_in_flight: usize,
        owing: std::collections::BTreeSet<String>,
        urgent: std::collections::BTreeSet<String>,
    ) -> Self {
        Self {
            state: std::sync::Mutex::new(RoundState {
                budget,
                full: budget,
                taken: std::collections::BTreeMap::new(),
                owing,
                urgent,
                running: 0,
                slow: 0,
                max_in_flight: max_in_flight.max(1),
            }),
            turn: std::sync::Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RoundState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Take one turn of the budget for `god` when its place in the round
    /// has come: [`Claim::Wait`] while another God owed work is behind it or
    /// an urgent God has not started, [`Claim::Spent`] once the budget is.
    /// It never blocks, so a God with turns in flight keeps settling them
    /// while it waits for its next place.
    fn try_claim(&self, god: &str, urgent: bool) -> Claim {
        let mut state = self.lock();
        state.owing.insert(god.to_string());
        // An urgent God stays urgent until its turn has started (see
        // `started`), so nothing normal begins ahead of it.
        if !urgent && state.urgent.remove(god) {
            self.turn.notify_all();
        }
        // Urgent work (person / priority: high / direct Abraxas charge)
        // always marks the round so normal turns cannot start ahead of it.
        // In sequential mode (cap 1) it waits for the active turn to finish
        // and then takes the very next slot — never overlapping it. In
        // parallel mode it may take one extra lane beyond the cap.
        if urgent {
            state.urgent.insert(god.to_string());
        }
        if state.budget == 0 {
            // Every turn still in flight is a slow one: the round rolls over
            // in place instead of waiting on them — one slow God never holds
            // the others' next turns. With faster turns in flight, wait for
            // them; with none, the round is over.
            if state.running > 0 && state.running == state.slow {
                state.budget = state.full;
                state.taken.clear();
            } else if state.running > 0 {
                return Claim::Wait;
            } else {
                return Claim::Spent;
            }
        }
        // Bounded across Gods as each God is bounded by its lanes. In
        // sequential mode this is a hard one-lane cap even for urgent work.
        let limit = state
            .max_in_flight
            .saturating_add(usize::from(urgent && state.max_in_flight > 1));
        if state.running >= limit {
            return Claim::Wait;
        }
        let mine = state.taken.get(god).copied().unwrap_or(0);
        let behind =
            |other: &String| other != god && state.taken.get(other).copied().unwrap_or(0) < mine;
        if !urgent
            && (state.urgent.iter().any(|other| other != god) || state.owing.iter().any(behind))
        {
            return Claim::Wait;
        }
        state.budget -= 1;
        // In flight from the claim on, so no other God's claim slips past
        // the bound while this one is being set up.
        state.running += 1;
        *state.taken.entry(god.to_string()).or_default() += 1;
        self.turn.notify_all();
        Claim::Granted
    }

    /// `god`'s claimed turn is about to run: normal turns may follow it.
    fn started(&self, god: &str) {
        let mut state = self.lock();
        if state.urgent.remove(god) {
            self.turn.notify_all();
        }
    }

    /// A turn in flight has run long: it stops holding the round back.
    fn slowed(&self) {
        self.lock().slow += 1;
    }

    /// A turn left its lane — answered, failed or evicted.
    fn finished(&self, slow: bool) {
        let mut state = self.lock();
        state.running = state.running.saturating_sub(1);
        if slow {
            state.slow = state.slow.saturating_sub(1);
        }
        self.turn.notify_all();
    }

    /// Give back a claimed turn that never ran.
    fn refund(&self, god: &str) {
        let mut state = self.lock();
        state.budget += 1;
        state.running = state.running.saturating_sub(1);
        if let Some(taken) = state.taken.get_mut(god) {
            *taken = taken.saturating_sub(1);
        }
        self.turn.notify_all();
    }

    /// `god` has nothing it can take now: nobody waits on it.
    fn idle(&self, god: &str) {
        let mut state = self.lock();
        state.owing.remove(god);
        state.urgent.remove(god);
        self.turn.notify_all();
    }
}

/// What [`Rounds::try_claim`] answers.
enum Claim {
    /// The turn is this God's: run it.
    Granted,
    /// Another God goes first in this round; ask again shortly.
    Wait,
    /// The round's budget is spent.
    Spent,
}

/// One of a God's turns in flight, and what settling it needs.
struct Lane<'scope> {
    being: String,
    messages: Vec<String>,
    message: String,
    universe: Universe,
    god_name: String,
    god_universe: String,
    turn: std::thread::ScopedJoinHandle<'scope, Dispatch>,
    in_flight: Option<InFlight>,
    /// Its rung on the turn ladder, and the instant it is evicted.
    kind: crate::turn_ladder::TurnKind,
    ceiling: std::time::Duration,
    deadline: std::time::Instant,
    /// When it started, and whether it has been counted slow.
    began: std::time::Instant,
    slow: bool,
}

/// How many of one God's beings run at once when nothing says: a window
/// runs every idle queued being of a God together, and the host ran them
/// one at a time — measured, 751 of 775 headless takes found the rest of
/// their court waiting behind a turn whose median is seven minutes.
pub const DEFAULT_GOD_LANES: usize = 4;

/// The most lanes a God may ask for.
const MAX_GOD_LANES: usize = 16;

/// How many of the God at `god_root`'s beings this host runs at once: the
/// God's own `lanes` in its workspace, else `KAOS_HOST_GOD_LANES`, else
/// [`DEFAULT_GOD_LANES`]. `1` is the old one-at-a-time host. Each being
/// still has at most one turn, and a local model's calls still queue on its
/// server when sequential inference is on.
#[must_use]
pub fn lanes(god_root: &std::path::Path) -> usize {
    std::fs::read_to_string(god_root.join("workspace.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|state| state["lanes"].as_u64())
        .filter(|lanes| *lanes > 0)
        .or_else(|| kaos_core::config::positive_number("KAOS_HOST_GOD_LANES"))
        .and_then(|lanes| usize::try_from(lanes).ok())
        .unwrap_or(DEFAULT_GOD_LANES)
        .clamp(1, MAX_GOD_LANES)
}

/// How many turns run at once across every God when
/// `KAOS_HOST_MAX_TURNS` does not say.
pub const DEFAULT_MAX_TURNS: usize = 12;

/// The most turns in flight at once across every God of a round.
#[must_use]
pub fn max_in_flight() -> usize {
    kaos_core::config::positive_number("KAOS_HOST_MAX_TURNS")
        .and_then(|turns| usize::try_from(turns).ok())
        .unwrap_or(DEFAULT_MAX_TURNS)
}

/// Whether the dispatcher runs exactly one being at a time across the whole
/// store, behind `KAOS_DISPATCH_SEQUENTIAL` (default on). Distinct from
/// `KAOS_SEQUENTIAL`, which queues Ollama *model calls*; this bounds the
/// whole dispatched turn — queue drain order, one active lane, no fan-out.
#[must_use]
pub fn dispatch_sequential() -> bool {
    // FINAL.md: sequential is the default. Only an explicit false spelling
    // opens parallel mode; unset means one active dispatched turn at a time.
    match kaos_core::config::setting("KAOS_DISPATCH_SEQUENTIAL") {
        None => true,
        Some(value) => !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no" | "parallel"
        ),
    }
}

/// The global in-flight bound the round actually uses: one lane in sequential
/// mode, otherwise `KAOS_HOST_MAX_TURNS` with its default.
#[must_use]
pub fn effective_max_in_flight() -> usize {
    if dispatch_sequential() {
        1
    } else {
        max_in_flight()
    }
}

/// A multiverse's live dispatch-order override, written by Abraxas's
/// `(sequence "sequential"|"parallel")` rite. Absent falls back to the
/// machine setting/default.
#[must_use]
pub fn dispatch_sequential_in(store: &std::path::Path) -> bool {
    match std::fs::read_to_string(crate::universe_dir_in(store).join("dispatch-mode")) {
        Ok(mode) if mode.trim().eq_ignore_ascii_case("parallel") => false,
        Ok(mode) if mode.trim().eq_ignore_ascii_case("sequential") => true,
        _ => dispatch_sequential(),
    }
}

/// Set a multiverse's dispatch ordering live and durably.
pub fn set_dispatch_sequential(store: &std::path::Path, sequential: bool) -> Result<(), String> {
    let path = crate::universe_dir_in(store).join("dispatch-mode");
    crate::atomic_write(
        &path,
        if sequential { "sequential" } else { "parallel" },
    )
}

#[must_use]
pub fn effective_max_in_flight_in(store: &std::path::Path) -> usize {
    if dispatch_sequential_in(store) {
        1
    } else {
        max_in_flight()
    }
}

/// How long a turn runs before it counts as slow when
/// `KAOS_HOST_SLOW_TURN_S` does not say: past it, the round no longer waits
/// on it to roll over.
pub const DEFAULT_SLOW_TURN: std::time::Duration = std::time::Duration::from_secs(120);

fn slow_after() -> std::time::Duration {
    kaos_core::config::positive_number("KAOS_HOST_SLOW_TURN_S")
        .map_or(DEFAULT_SLOW_TURN, std::time::Duration::from_secs)
}

/// How long a retried charge waits per failure so far: a wire that timed out
/// gets a breath, not the rest of the pass.
const RETRY_BACKOFF: std::time::Duration = std::time::Duration::from_secs(30);

/// The longest a retried charge rests between attempts.
const MAX_RETRY_BACKOFF: std::time::Duration = std::time::Duration::from_secs(480);

/// How long a manager woken by one worker's report waits while its other
/// workers still run, so that one turn reads their reports together.
const REPORT_GATHER: std::time::Duration = std::time::Duration::from_secs(120);

/// A rest that lasts the rest of this pass: parked or unsettleable work.
const REST_FOR_PASS: std::time::Duration = std::time::Duration::from_secs(86_400);

/// How often a God waiting for its place in the round asks again.
const CLAIM_TICK: std::time::Duration = std::time::Duration::from_millis(500);

/// The stores whose host is handing over to a rebuilt binary: their rounds
/// let the turns in flight finish and start no new ones.
static STOPPING: std::sync::Mutex<std::collections::BTreeSet<std::path::PathBuf>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Start no new turns in `store`'s rounds from now on; the turns already
/// running finish and settle as usual.
pub fn stop_taking(store: &std::path::Path) {
    STOPPING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(store.to_path_buf());
}

/// [`stop_taking`] for every store this process dispatches: what a host
/// handing over asks, since an unscoped host works stores of its own finding.
static STOPPING_ALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Start no new turns in any store from now on.
pub fn stop_taking_all() {
    STOPPING_ALL.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn stopping(store: &std::path::Path) -> bool {
    STOPPING_ALL.load(std::sync::atomic::Ordering::SeqCst)
        || STOPPING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(store)
}

/// Each store's round generation. The host's self-heal starts a new one
/// ([`abandon_round`]); a round of an older generation starts nothing new,
/// settles nothing and lets go of its Gods.
static GENERATIONS: std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn generation(store: &std::path::Path) -> u64 {
    GENERATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(store)
        .copied()
        .unwrap_or(0)
}

/// Restart `store`'s dispatching in place. The round running now is
/// abandoned: it takes nothing more and settles nothing, and every turn it
/// has in flight is told to stop and lets go of its claim — so the next
/// round's sweep finds the claim nobody's, puts the charge back at the head
/// with what already ran (see [`sweep_corpses`]) and runs it again. Answers
/// how many claims were released.
pub fn abandon_round(store: &std::path::Path) -> usize {
    *GENERATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(store.to_path_buf())
        .or_default() += 1;
    let mut map = in_flight();
    let released: Vec<(std::path::PathBuf, u64)> = map
        .keys()
        .filter(|(root, _)| root.parent() == Some(store))
        .cloned()
        .collect();
    for key in &released {
        if let Some((_, cancel)) = map.remove(key) {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    released.len()
}

fn modified_ms(path: &std::path::Path) -> Option<u64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    u64::try_from(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()).ok()
}

/// Whether dispatching in `store` is wedged: work is waiting that a round
/// could take, and nothing has moved — no line in the dispatch log, no step
/// in a turn this process runs — since `since` (milliseconds) for at least
/// `after`. Answers what was seen, for the host's log.
#[must_use]
pub fn wedged(
    registries: &[Registry],
    store: &std::path::Path,
    since: u64,
    after: std::time::Duration,
) -> Option<String> {
    let now = crate::stamp();
    let mut moved = since;
    moved =
        moved.max(modified_ms(&crate::universe_dir_in(store).join("dispatch.log")).unwrap_or(0));
    for ((root, id), _) in in_flight().iter() {
        if root.parent() == Some(store) {
            moved = moved
                .max(modified_ms(&root.join("headless").join(format!("{id}.trace"))).unwrap_or(0));
        }
    }
    let still = now.saturating_sub(moved);
    if u128::from(still) < after.as_millis() {
        return None;
    }
    let mut waiting = 0usize;
    for registry in registries {
        let cosmos = Cosmos::read_in(store, registry);
        for god in &cosmos.gods {
            // A God a window holds is that window's; one this process holds
            // is this round's, and its waiting work counts.
            let ours = in_flight().keys().any(|(root, _)| root == &god.root);
            if god.open && !ours {
                continue;
            }
            // Work a round could take, and work held by a turn of this
            // process — a hung turn's claim is waiting work too.
            let owed = owed(god);
            let flying = in_flight();
            waiting += god
                .beings
                .iter()
                .filter(|being| {
                    owed.contains(&being.id.to_string())
                        || flying.contains_key(&(god.root.clone(), being.id))
                })
                .map(|being| being.queued)
                .sum::<usize>();
        }
    }
    (waiting > 0).then(|| {
        format!(
            "the dispatch round has moved nothing for {}s while {waiting} item(s) wait",
            still / 1000
        )
    })
}

/// How long a round may move nothing while work waits before the host
/// restarts it: `KAOS_HOST_WEDGE_S`, else ten minutes.
#[must_use]
pub fn wedge_after() -> std::time::Duration {
    std::time::Duration::from_secs(
        kaos_core::config::positive_number("KAOS_HOST_WEDGE_S").unwrap_or(600),
    )
}

/// One line in the dispatch log: the pass record a diagnosis reads first.
/// Every take, every skip and why, every answer and failure is written
/// where `<god store>/.universe/dispatch.log` holds it — because a
/// dispatcher that said nothing about its decisions could only be
/// understood by archaeology.
fn note(log: &std::path::Path, text: &str) {
    // One log entry is one line. Turn results and session tails carry
    // embedded newlines, and a multi-piece `format!` in `append_line` makes
    // several write syscalls — concurrent god passes then interleave mid-line
    // (observed live: two "pass begins" entries fused on one line) and later
    // reads see two entries as one. Flatten before writing, as the chronicle's
    // `clean()` does for its own one-line-per-fact store.
    let flat: String = text
        .replace(['\n', '\r', '\t'], " ")
        .chars()
        .take(2000)
        .collect();
    let _ = crate::append_line(log, &format!("{} {flat}", crate::stamp()));
}

/// Write one line in `store`'s dispatch log, as the dispatcher does.
pub fn record(store: &std::path::Path, text: &str) {
    note(&crate::universe_dir_in(store).join("dispatch.log"), text);
}

/// Take and run the charges a store is waiting on: up to
/// [`calls_per_pass`] queued turns across its Gods, Gods in parallel and in
/// rounds, each turn against the mind its being is attuned to and written
/// into that being's universe's chronicle.
///
/// The queue is the workspace's own field. Its head is claimed there before
/// the model is asked — the being is marked running with this process's pid,
/// so a second host cannot take it twice — but it is only removed once the
/// turn settles: a provider timeout used to lose the charge it was answering.
///
/// `within` is the universe whose beat this is: only Gods living there are
/// worked. A host is scoped — `kaos pleroma run --in pleroma` is a promise
/// that the other universes are left alone — and a dispatcher that read the
/// whole store broke that promise in the most expensive way there is, by
/// spending model turns on somebody else's God. An empty `within` works every
/// universe, which is what a caller that is not a universe's tick wants.
pub fn pass(registry: &Registry, store: &std::path::Path, within: &str) -> Vec<Dispatch> {
    pass_with(registry, store, within, dispatch_bounded)
}

/// How long an evicted turn has to stop once told to before its lane lets
/// go of it for good.
const EVICTION_GRACE: std::time::Duration = std::time::Duration::from_secs(20);

/// Run `work` on a thread of its own and wait for it — until `cancel` is set
/// and `grace` has passed, when the wait ends with `None` and the
/// thread is left to finish alone. A turn blocked inside a call that never
/// returns can hold nothing but that thread: not its lane, not its God, not
/// the round.
fn unless_cancelled<T: Send + 'static>(
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    grace: std::time::Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let root = crate::root::Root::active();
    let priority = kaos_agent::inference::priority_now();
    let spawned = std::thread::Builder::new()
        .name("kaos-turn".into())
        .spawn(move || {
            let result = kaos_agent::inference::with_priority(priority, || root.scoped(work));
            let _ = sender.send(result);
        });
    if spawned.is_err() {
        return None;
    }
    let mut cancelled_at: Option<std::time::Instant> = None;
    loop {
        match receiver.recv_timeout(std::time::Duration::from_millis(250)) {
            Ok(value) => return Some(value),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if cancel
                    .as_ref()
                    .is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::SeqCst))
                {
                    let at = *cancelled_at.get_or_insert_with(std::time::Instant::now);
                    if at.elapsed() >= grace {
                        return None;
                    }
                }
            }
        }
    }
}

/// [`dispatch`], on a thread a hung turn cannot take the round down with.
fn dispatch_bounded(
    cosmos: &Cosmos,
    universe: &Universe,
    god_id: &str,
    being_id: &str,
    message: &str,
) -> Dispatch {
    let cancel = cosmos
        .gods
        .iter()
        .find(|god| god.id == god_id)
        .and_then(|god| cancel_of(&god.root, being_id.parse().ok()?));
    let owned = (
        Cosmos {
            store: cosmos.store.clone(),
            gods: cosmos.gods.clone(),
        },
        universe.clone(),
        god_id.to_string(),
        being_id.to_string(),
        message.to_string(),
    );
    unless_cancelled(cancel, EVICTION_GRACE, move || {
        let (cosmos, universe, god, being, message) = owned;
        dispatch(&cosmos, &universe, &god, &being, &message)
    })
    .unwrap_or_else(|| Dispatch {
        god: god_id.to_string(),
        being: being_id.to_string(),
        model: String::new(),
        message: message.to_string(),
        answer: Err(
            "turn timed out: evicted, and it did not stop when told; left to finish alone".into(),
        ),
    })
}

fn pass_with(
    registry: &Registry,
    store: &std::path::Path,
    within: &str,
    run: impl Fn(&Cosmos, &Universe, &str, &str, &str) -> Dispatch + Sync,
) -> Vec<Dispatch> {
    pass_spending(registry, store, within, calls_per_pass(), run)
}

fn pass_spending(
    registry: &Registry,
    store: &std::path::Path,
    within: &str,
    budget: usize,
    run: impl Fn(&Cosmos, &Universe, &str, &str, &str) -> Dispatch + Sync,
) -> Vec<Dispatch> {
    pass_tuned(
        registry,
        store,
        within,
        Tuning {
            budget,
            max_in_flight: effective_max_in_flight_in(store),
            slow_after: slow_after(),
        },
        run,
    )
}

/// How a round spends: its budget of turns, the most in flight at once
/// across Gods, and how long a turn runs before the round stops waiting on it.
#[derive(Clone, Copy)]
struct Tuning {
    budget: usize,
    max_in_flight: usize,
    slow_after: std::time::Duration,
}

fn pass_tuned(
    registry: &Registry,
    store: &std::path::Path,
    within: &str,
    tuning: Tuning,
    run: impl Fn(&Cosmos, &Universe, &str, &str, &str) -> Dispatch + Sync,
) -> Vec<Dispatch> {
    let Tuning {
        budget,
        max_in_flight,
        slow_after,
    } = tuning;
    // Hard pause gate (I2): one atomic read of the multiverse catalogue
    // before any sweep, log line, lock or thread. A paused multiverse runs
    // nothing, logs nothing and schedules nothing.
    if crate::multiverse::paused_registry(&registry.root) {
        return Vec::new();
    }
    let log = crate::universe_dir_in(store).join("dispatch.log");
    sweep_corpses(store, registry, within, &log);

    // Rounds across Gods: each God holding work is offered a turn before any
    // God takes its second, so a God charged a hundred times cannot starve a
    // God charged once. The Gods themselves run concurrently — model calls
    // wait on the network, not the CPU. Every turn is claimed, run and
    // finished under its God's writer lock — the same exclusion a visual
    // window's turn holds — so a God's turns stay serial and an editor still
    // cannot race a dispatch.
    let ownership = crate::multiverse::Catalog::around(&registry.root).ok();
    let cosmos = Cosmos::read_in(store, registry);
    let mut gods: Vec<String> = cosmos
        .gods
        .iter()
        .filter(|god| {
            !god.open
                && (within.is_empty() || god.universe == within)
                && ownership
                    .as_ref()
                    .is_none_or(|(catalog, selected)| catalog.home_of(&god.id).id == selected.id)
        })
        .map(|god| god.id.clone())
        .collect();
    gods.sort();
    gods.dedup();
    if gods.is_empty() {
        return Vec::new();
    }
    // Seed fairness and priority from one workspace read per eligible God.
    // The queue may be deep: never reload the whole roster for every being.
    let mut owing = std::collections::BTreeSet::new();
    let mut urgent = std::collections::BTreeSet::new();
    for god in &cosmos.gods {
        if gods.binary_search(&god.id).is_err() || crate::workspace::open_wanted(&god.root) {
            continue;
        }
        let ready = owed_with(god, |_, agent| {
            if !urgent.contains(&god.id) && being_urgency(agent) == 0 {
                urgent.insert(god.id.clone());
            }
        });
        if !ready.is_empty() {
            owing.insert(god.id.clone());
        }
    }
    let log_round = !owing.is_empty() || !in_flight().is_empty();
    if log_round {
        note(&log, &format!("pass begins (within {within:?})"));
    }
    let rounds = Rounds::bounded(budget, max_in_flight, owing, urgent);
    // The host's self-heal restarts a wedged round by moving the store to a
    // new generation: this round then takes nothing more and settles nothing.
    let born = generation(store);
    let abandoned = || generation(store) != born;

    let run = &run;
    let listening = Listening::new(gods.len() + 1, crate::host::wake_path(store));
    let results = std::sync::Mutex::new(Vec::new());
    let serve = |god_id: &String| {
        // However this God's thread ends — a panic included — nobody in the
        // round is left waiting on it.
        struct Leaves<'a>(&'a Rounds, &'a str);
        impl Drop for Leaves<'_> {
            fn drop(&mut self) {
                self.0.idle(self.1);
            }
        }
        let _leaves = Leaves(&rounds, god_id);
        let mut idle = false;
        let mut dropped = 0usize;
        let mut runs: Vec<Dispatch> = Vec::new();
        // The order this God's beings were last served in, oldest first,
        // carried across passes. The pick is the owing being served least
        // recently (never served counts as oldest). Two earlier shapes
        // starved real queues: a fresh set per pass re-took the snapshot's
        // first beings every pass, and a carried *set* filled up once every
        // being had been served — after that the pick fell back to the
        // snapshot's first owed being, the manager, whose queue never
        // empties (links, letters and reports keep landing in it), and the
        // workers' charges sat queued for hours. A being counts as served
        // only once its turn landed: a take that failed or never ran keeps
        // its place at the front.
        let served_file = log
            .parent()
            .map(|dir| dir.join(format!("dispatch-served-{god_id}.json")));
        let mut served: Vec<String> = served_file
            .as_deref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
            .unwrap_or_default();
        // A being that may not be taken yet, and the instant it may again: a
        // retried charge backs off rather than spending the pass on one
        // failing wire, and a manager gathers its workers' reports while
        // they are still running. Both used to rest "until the next pass",
        // and a pass lasts while anyone works — measured: a worker's report
        // waited a median 44 minutes (p90 three hours) for its manager.
        let mut resting: std::collections::BTreeMap<String, std::time::Instant> =
            std::collections::BTreeMap::new();
        // Managers waiting for their workers' reports, and until when. Only
        // while this God has turns in flight: with none, nothing is coming.
        let mut gathering: std::collections::BTreeMap<String, std::time::Instant> =
            std::collections::BTreeMap::new();
        // From the latest look: who manages whom, and which beings could be
        // taken then (in flight or owed) — the reports a manager may expect.
        let mut managers: std::collections::BTreeMap<String, Option<u64>> =
            std::collections::BTreeMap::new();
        let mut takeable: Vec<String> = Vec::new();
        let root = god_root_of(store, god_id);
        let width = lanes(&root);
        let wake = crate::host::wake_path(store);
        std::thread::scope(|turns| {
            // This God's turns in flight. They run beside one another, as a
            // window runs a God's beings; this thread alone claims, settles
            // and tends the workspace, under the God's lock, which it holds
            // while any lane runs — so to every other process the God reads
            // as held exactly as it did when its turns ran one at a time.
            let mut lanes: Vec<Lane<'_>> = Vec::new();
            // Turns evicted at their ceiling that have not let go yet: their
            // being rests until they do, so the re-run never overlaps them.
            let mut zombies: Vec<(String, std::thread::ScopedJoinHandle<'_, Dispatch>)> =
                Vec::new();
            let mut lock: Option<crate::workspace::Lock> = None;
            let mut closing = false;
            let mut released = false;
            let mut look = true;
            let mut looked = std::time::Instant::now();
            let mut signal = std::fs::read_to_string(&wake).unwrap_or_default();
            // Defer plugin loading until there is work. A broken gate is
            // different from having no gate installed.
            let budget_gate = std::cell::OnceCell::new();
            loop {
                let mut index = 0;
                while index < lanes.len() {
                    if !lanes[index].turn.is_finished() {
                        index += 1;
                        continue;
                    }
                    let lane = lanes.swap_remove(index);
                    look = true;
                    rounds.finished(lane.slow);
                    let Lane {
                        being: being_id,
                        messages,
                        message,
                        universe,
                        god_name,
                        god_universe,
                        turn,
                        in_flight,
                        ..
                    } = lane;
                    let result = match turn.join() {
                        Ok(result) => result,
                        Err(panic) => {
                            // Leave the pass before the panic carries on:
                            // a God that never left kept its watcher
                            // listening forever.
                            listening.leave(std::mem::take(&mut idle));
                            std::panic::resume_unwind(panic)
                        }
                    };
                    if in_flight.as_ref().is_some_and(|flight| !flight.owns()) {
                        // Released by a restarted round: the charge is the
                        // next round's now, and settling it here would
                        // write over that round's claim.
                        note(
                            &log,
                            &format!(
                                "late {god_id}/{being_id}: a released turn ended; its charge runs again in the new round"
                            ),
                        );
                        continue;
                    }
                    let finished = if result.answer.is_ok() {
                        "answered"
                    } else {
                        "failed"
                    };
                    note(
                        &log,
                        &format!(
                            "{finished} {god_id}/{being_id}: {}",
                            match &result.answer {
                                Ok(text) => text.chars().take(100).collect::<String>(),
                                Err(error) => error.chars().take(100).collect(),
                            }
                        ),
                    );
                    let completion = complete_turn(
                        &root,
                        &crate::universe_dir_in(store),
                        god_id,
                        &god_name,
                        &god_universe,
                        &being_id,
                        &messages,
                        &result.answer,
                    );
                    drop(in_flight);
                    let now = std::time::Instant::now();
                    match completion {
                        Err(error) => {
                            resting.insert(being_id.clone(), now + REST_FOR_PASS);
                            runs.push(Dispatch {
                                answer: Err(error),
                                ..result
                            });
                        }
                        Ok((woken_parent, settled)) => {
                            // A report wakes its manager in this pass. While
                            // a worker of its still runs or has work queued,
                            // the manager waits a little so one turn reads
                            // every report rather than one turn per report.
                            if let Some(parent) = woken_parent {
                                let reports_to = |being: &String| {
                                    managers
                                        .get(being)
                                        .copied()
                                        .flatten()
                                        .map(|id| id.to_string())
                                        .as_deref()
                                        == Some(parent.as_str())
                                };
                                // Its own next charge is a report coming too.
                                let siblings = lanes.iter().any(|other| reports_to(&other.being))
                                    || takeable.iter().any(reports_to)
                                    || matches!(settled, Settled::Done)
                                        && queue_head(&root, &being_id).is_some();
                                // Either way it goes behind the beings of
                                // this God already waiting, not ahead of them.
                                served.retain(|done| done != &parent);
                                served.push(parent.clone());
                                if siblings {
                                    gathering.entry(parent).or_insert(now + REPORT_GATHER);
                                } else {
                                    gathering.remove(&parent);
                                }
                                crate::host::wake(store);
                            }
                            match &settled {
                                Settled::Done => {
                                    served.retain(|done| done != &being_id);
                                    served.push(being_id.clone());
                                }
                                Settled::Retry(retries) => {
                                    let backoff = retry_backoff(*retries);
                                    resting.insert(being_id.clone(), now + backoff);
                                    note(
                                        &log,
                                        &format!(
                                            "requeue {god_id}/{being_id}: retry {retries} of \
                                             {MAX_DISPATCH_RETRIES}, the same charge in {}s",
                                            backoff.as_secs()
                                        ),
                                    );
                                }
                                Settled::Parked(reason) => {
                                    resting.insert(being_id.clone(), now + REST_FOR_PASS);
                                    note(&log, &format!("park {god_id}/{being_id}: {reason}"));
                                    let fact = Fact::new(
                                        &universe.id,
                                        &being_id,
                                        "parked",
                                        &god_name,
                                        &format!(
                                            "{reason} · {}",
                                            message.chars().take(200).collect::<String>()
                                        ),
                                    );
                                    let _ = Chronicle::open(&universe).remember(&fact);
                                }
                            }
                            runs.push(result);
                        }
                    }
                }
                // A turn running long stops holding the round back: once only
                // slow turns are in flight, the round rolls over in place.
                for lane in &mut lanes {
                    if !lane.slow && lane.began.elapsed() >= slow_after && !lane.turn.is_finished()
                    {
                        lane.slow = true;
                        rounds.slowed();
                        note(
                            &log,
                            &format!(
                                "slow {god_id}/{}: running {}s; the round no longer waits on it",
                                lane.being,
                                lane.began.elapsed().as_secs()
                            ),
                        );
                    }
                }
                // The ladder's hard wall: a turn still running at its ceiling
                // is evicted. The God stops waiting on it, its claimed charge
                // goes back to the head of the queue and its being reads idle;
                // the turn is told to stop, and its being rests until it has.
                let now = std::time::Instant::now();
                let mut index = 0;
                while index < lanes.len() {
                    if lanes[index].deadline > now || lanes[index].turn.is_finished() {
                        index += 1;
                        continue;
                    }
                    let lane = lanes.swap_remove(index);
                    look = true;
                    rounds.finished(lane.slow);
                    if let Some(flight) = &lane.in_flight {
                        flight.cancel();
                    }
                    let error = format!(
                        "turn timed out: a {} turn passed its {}s ceiling and was evicted; its charge is requeued",
                        lane.kind.name(),
                        lane.ceiling.as_secs()
                    );
                    note(&log, &format!("timeout {god_id}/{}: {error}", lane.being));
                    if lane.in_flight.as_ref().is_none_or(InFlight::owns) {
                        match complete_turn(
                            &root,
                            &crate::universe_dir_in(store),
                            god_id,
                            &lane.god_name,
                            &lane.god_universe,
                            &lane.being,
                            &lane.messages,
                            &Err(error.clone()),
                        ) {
                            Ok((_, Settled::Parked(reason))) => {
                                note(&log, &format!("park {god_id}/{}: {reason}", lane.being));
                            }
                            Ok(_) => {}
                            Err(failure) => {
                                note(
                                    &log,
                                    &format!(
                                        "timeout {god_id}/{}: could not settle: {failure}",
                                        lane.being
                                    ),
                                );
                            }
                        }
                    }
                    resting.insert(lane.being.clone(), now + REST_FOR_PASS);
                    runs.push(Dispatch {
                        god: lane.god_name.clone(),
                        being: lane.being.clone(),
                        model: String::new(),
                        message: lane.message.clone(),
                        answer: Err(error),
                    });
                    drop(lane.in_flight);
                    zombies.push((lane.being, lane.turn));
                }
                let mut index = 0;
                while index < zombies.len() {
                    if !zombies[index].1.is_finished() {
                        index += 1;
                        continue;
                    }
                    let (being, turn) = zombies.swap_remove(index);
                    let _ = turn.join();
                    resting.remove(&being);
                    look = true;
                }
                if abandoned() && !released {
                    note(
                        &log,
                        &format!("abandon {god_id}: the host restarted this round; it lets go of the God and settles nothing more"),
                    );
                    released = true;
                    closing = true;
                }
                if released {
                    lock = None;
                }
                if stopping(store) && !closing {
                    note(
                        &log,
                        &format!("stop {god_id}: the host is handing over to a rebuilt binary"),
                    );
                    closing = true;
                }
                if lanes.is_empty() {
                    // Between turns the God is free: a window may take it.
                    lock = None;
                    if closing {
                        break;
                    }
                }
                if closing {
                    if lock.is_some() {
                        tend_inboxes(&root, god_id, &log);
                    }
                    listening.working(&mut idle);
                    std::thread::sleep(LISTEN_TICK);
                    continue;
                }
                // Letters a window's `god.message` left here and rites cast
                // at the God, delivered while its turns run rather than after.
                if lock.is_some() {
                    tend_inboxes(&root, god_id, &log);
                } else if let Ok(_lock) = crate::workspace::Lock::acquire(&root) {
                    tend_inboxes(&root, god_id, &log);
                }
                let now = std::time::Instant::now();
                let resting_before = resting.len() + gathering.len();
                resting.retain(|_, until| *until > now);
                gathering.retain(|_, until| *until > now);
                let current = std::fs::read_to_string(&wake).unwrap_or_default();
                if current != signal {
                    signal = current;
                    look = true;
                }
                // With turns in flight there is nothing new to read until
                // one ends, a rest ends, something is cast, or a while passed.
                if !lanes.is_empty()
                    && !look
                    && resting.len() + gathering.len() == resting_before
                    && looked.elapsed() < LISTEN_AT_MOST
                {
                    listening.working(&mut idle);
                    std::thread::sleep(LISTEN_TICK);
                    continue;
                }
                look = false;
                looked = now;
                let cosmos = Cosmos::read_in(store, registry);
                let Some(god) = cosmos.gods.iter().find(|god| &god.id == god_id) else {
                    closing = true;
                    continue;
                };
                // A snapshot learns `open` by trying the God's lock, so a
                // peer's snapshot taken this instant makes this God look open
                // to itself: it found nothing owed and sat the round out.
                // Open only counts when the lock really is held — by someone
                // other than this thread.
                if lock.is_none() && god.open && crate::workspace::Lock::acquire(&god.root).is_ok()
                {
                    look = true;
                    continue;
                }
                // Fair pick among this God's owing beings: urgent work first,
                // then the one served least recently — a round-robin over
                // every owing being, not the two longest queues and not
                // whoever sits first in the snapshot.
                let mut urgency_of = std::collections::BTreeMap::new();
                // Its own God, open or not: while lanes run, the lock that
                // makes it read as open is this thread's.
                let held_here =
                    lock.is_some() || !god.open && !crate::workspace::open_wanted(&god.root);
                let owed: Vec<String> = if held_here {
                    owed_with(god, |id, agent| {
                        urgency_of.insert(id.to_owned(), being_urgency(agent));
                    })
                } else {
                    Vec::new()
                }
                    .into_iter()
                    .filter(|being| !resting.contains_key(being) && !gathering.contains_key(being))
                    .filter(|being| lanes.iter().all(|lane| &lane.being != being))
                    .collect();
                managers = god
                    .beings
                    .iter()
                    .map(|being| (being.id.to_string(), being.manager))
                    .collect();
                takeable = owed.clone();
                // On a tie, a worker starts before a being that manages
                // others: its turn's report is what the manager will read.
                let manages = |being: &String| {
                    god.beings
                        .iter()
                        .any(|other| other.manager.map(|id| id.to_string()).as_ref() == Some(being))
                };
                let pick = owed
                    .iter()
                    .min_by_key(|being| {
                        (
                            urgency_of.get(*being).copied().unwrap_or(2),
                            served.iter().position(|done| done == *being),
                            manages(being),
                        )
                    })
                    .cloned()
                    // Urgent work — the person's now, a bypass — takes one
                    // lane beyond the God's width rather than wait for one.
                    .filter(|being| {
                        lanes.len() < width
                            || lanes.len() == width && urgency_of.get(being).copied() == Some(0)
                    });
                let Some(being_id) = pick else {
                    // Nothing in flight and nothing else to start: no report
                    // is coming, so a gathering manager reads what it has.
                    if lanes.is_empty() && !gathering.is_empty() {
                        gathering.clear();
                        look = true;
                        continue;
                    }
                    if owed.is_empty() {
                        rounds.idle(god_id);
                    }
                    // An evicted turn still letting go holds its being's next
                    // run: this God is still working until it has.
                    if lanes.is_empty() && zombies.is_empty() {
                        if listening.wait(&mut idle) {
                            look = true;
                            continue;
                        }
                        break;
                    }
                    listening.working(&mut idle);
                    std::thread::sleep(LISTEN_TICK);
                    continue;
                };
                listening.working(&mut idle);
                // A window is waiting for this God: start nothing new, so it
                // takes the lock when the turns already running end.
                if crate::workspace::open_wanted(&god.root) {
                    note(&log, &format!("skip {god_id}: a window is opening it"));
                    closing = true;
                    continue;
                }
                let rank = urgency_of.get(&being_id).copied().unwrap_or(2);
                let urgent = rank == 0;
                match rounds.try_claim(god_id, urgent) {
                    Claim::Spent => {
                        note(
                            &log,
                            &format!("stop {god_id}: the pass's {budget} turn(s) are spent"),
                        );
                        closing = true;
                        continue;
                    }
                    Claim::Wait => {
                        // Another God's turn comes first in this round.
                        look = true;
                        std::thread::sleep(CLAIM_TICK);
                        continue;
                    }
                    Claim::Granted => {}
                }
                if lock.is_none() {
                    match crate::workspace::Lock::acquire(&god.root) {
                        Ok(held) => lock = Some(held),
                        Err(_) => {
                            rounds.refund(god_id);
                            note(&log, &format!("skip {god_id}: god is held open"));
                            closing = true;
                            continue;
                        }
                    }
                }
                // A pass can outlive a pause request by hours. Finish work
                // already running, but never take its next queued charge.
                if crate::multiverse::paused_registry(&registry.root) {
                    rounds.refund(god_id);
                    closing = true;
                    continue;
                }
                promote(&god.root, &being_id);
                let Some(messages) = queue_head(&god.root, &being_id) else {
                    rounds.refund(god_id);
                    resting.insert(being_id.clone(), now + RETRY_BACKOFF);
                    continue;
                };
                let message = messages.join("\n\n");
                let just_dropped = decayed(&god.root, &being_id, &message);
                dropped += just_dropped;
                if just_dropped > 0 {
                    rounds.refund(god_id);
                    look = true;
                    continue;
                }
                // The budgeter plugin, when one is installed and a balance is
                // known, stands between the charge and the model call. Its
                // thresholds live in the plugin; the host only asks.
                let gate = budget_gate.get_or_init(|| crate::plugins::ChargeGate::load(store));
                if let Err(reason) = check_budget(store, gate, &message) {
                    note(&log, &format!("budget deny {god_id}/{being_id}: {reason}"));
                    rounds.refund(god_id);
                    closing = true;
                    continue;
                }
                // Registered before the claim is written, so no reader in this
                // process ever sees the claim without the turn behind it.
                let in_flight = being_id
                    .parse::<u64>()
                    .ok()
                    .map(|id| InFlight::enter(&god.root, id));
                if !claim_queue_head(&god.root, &being_id, &messages) {
                    rounds.refund(god_id);
                    resting.insert(being_id.clone(), now + RETRY_BACKOFF);
                    note(
                        &log,
                        &format!("skip {god_id}/{being_id}: queue moved under the pass"),
                    );
                    continue;
                }
                note(
                    &log,
                    &format!(
                        "take {god_id}/{being_id}: {}",
                        message.chars().take(100).collect::<String>()
                    ),
                );
                let universe = registry
                    .resolve(&god.universe)
                    .unwrap_or_else(|_| registry.active());
                rounds.started(god_id);
                let god_name = god.name.clone();
                let god_universe = god.universe.clone();
                let kind = god
                    .beings
                    .iter()
                    .find(|being| being.id.to_string() == being_id)
                    .map_or(crate::turn_ladder::TurnKind::Build, |being| {
                        crate::turn_ladder::TurnKind::of(
                            &being.name,
                            &being.task,
                            manages(&being_id),
                            being.vigil.is_some(),
                            &message,
                        )
                    });
                let ceiling =
                    crate::turn_ladder::ceiling(&god.root, kind, host_turn_budget(&god.root));
                // A charge a turn was interrupted in is handed back with what
                // already ran, so the re-run finishes it instead of redoing it.
                let mut charge = resumed_charge(&god.root, &being_id, &message);
                // Draft and prove in the imaginary, land in the real: a charge
                // that belongs in a plane is told so, and how.
                if crate::plane::current().is_none() {
                    // Overload is what this thread can judge: a stall
                    // diagnosis here would read this God's own lock as one.
                    let court = crate::plane::Court {
                        queued: god.beings.iter().map(|being| being.queued).sum(),
                        stalled: false,
                    };
                    if let Some(why) = crate::plane::when(&message, court) {
                        note(&log, &format!("imaginary {god_id}/{being_id}: {why:?} — the turn is told to work in a plane"));
                        charge.push_str(&crate::plane::directive(why, &god.cwd));
                    }
                }
                let (being, realm) = (being_id.clone(), universe.clone());
                let priority = inference_priority(&message, rank);
                let turn = turns.spawn(move || {
                    kaos_agent::inference::with_priority(priority, || {
                        run(&cosmos, &realm, god_id, &being, &charge)
                    })
                });
                lanes.push(Lane {
                    being: being_id,
                    messages,
                    message,
                    universe,
                    god_name,
                    god_universe,
                    turn,
                    in_flight,
                    kind,
                    ceiling,
                    deadline: std::time::Instant::now() + ceiling,
                    began: std::time::Instant::now(),
                    slow: false,
                });
                // Fill the next free lane straight away.
                look = true;
            }
        });
        if let Some(path) = &served_file {
            if served.is_empty() {
                let _ = std::fs::remove_file(path);
            } else if let Err(error) =
                crate::atomic_write(path, &serde_json::to_string(&served).unwrap_or_default())
            {
                note(&log, &format!("served-set write failed: {error}"));
            }
        }
        if dropped > 0 {
            note(
                &log,
                &format!("decay dropped {dropped} duplicate charge(s) in {god_id}"),
            );
        }
        listening.leave(idle);
        results
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(runs);
    };
    // One thread per God rather than a pool: a God listening for work sleeps,
    // and a sleeper on a pool thread would keep an unstarted God from running.
    std::thread::scope(|threads| {
        for god_id in &gods {
            threads.spawn(|| serve(god_id));
        }
        // A God founded while this pass runs gets its own thread here instead
        // of waiting for every other God's turns to end.
        let mut started: std::collections::BTreeSet<String> = gods.iter().cloned().collect();
        let mut idle = true;
        listening.wait_start(&mut idle);
        while !stopping(store) && !abandoned() && listening.wait(&mut idle) {
            let cosmos = Cosmos::read_in(store, registry);
            let owing: std::collections::BTreeSet<String> =
                take(&cosmos).into_iter().map(|(god, _, _)| god).collect();
            for god in &cosmos.gods {
                let fresh = !god.open
                    && owing.contains(&god.id)
                    && (within.is_empty() || god.universe == within)
                    && ownership.as_ref().is_none_or(|(catalog, selected)| {
                        catalog.home_of(&god.id).id == selected.id
                    })
                    && started.insert(god.id.clone());
                if fresh {
                    note(&log, &format!("joins pass: {}", god.id));
                    listening.arrive();
                    let god_id = god.id.clone();
                    let serve = &serve;
                    threads.spawn(move || serve(&god_id));
                }
            }
        }
        listening.leave(idle);
    });
    let results = results
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if log_round {
        note(&log, &format!("pass ends: {} turn(s) run", results.len()));
    }
    results
}
/// What the dispatcher is doing, per God: how deep its queues are, what is
/// running and parked, how many turns the latest round took from it, and how
/// many of its turns timed out in the last hour — read from the workspaces
/// and the dispatch log. `kaos pleroma health`.
#[must_use]
pub fn health(registry: &Registry, store: &std::path::Path) -> String {
    use std::fmt::Write as _;
    let now = crate::stamp();
    let log = std::fs::read(crate::universe_dir_in(store).join("dispatch.log")).unwrap_or_default();
    // The tail is enough: the latest round and the last hour.
    let tail = String::from_utf8_lossy(&log[log.len().saturating_sub(4 << 20)..]).into_owned();
    let lines: Vec<(u64, &str)> = tail
        .lines()
        .filter_map(|line| {
            let (at, text) = line.split_once(' ')?;
            Some((at.parse().ok()?, text))
        })
        .collect();
    let last_pass = lines
        .iter()
        .rev()
        .find(|(_, text)| text.starts_with("pass begins"))
        .map(|(at, _)| *at);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "dispatch · last pass {} · {} turn(s) a round · soft clock {} · hard ceilings {}",
        last_pass.map_or_else(
            || "never".to_string(),
            |at| format!(
                "{}Z ({}s ago)",
                kaos_core::run_model::stamp(at / 1000).unwrap_or_default(),
                now.saturating_sub(at) / 1000
            )
        ),
        calls_per_pass(),
        kaos_core::config::positive_number("KAOS_AGENT_TURN_BUDGET_S")
            .or_else(|| kaos_core::config::positive_number("KAOS_HOST_TURN_BUDGET_S"))
            .map_or_else(
                || "ceiling less 120s".to_string(),
                |seconds| format!("pinned at {seconds}s")
            ),
        {
            use crate::turn_ladder::TurnKind;
            [
                TurnKind::Watcher,
                TurnKind::Routine,
                TurnKind::Review,
                TurnKind::Build,
            ]
            .iter()
            .map(|kind| {
                let seconds = kaos_core::config::positive_number(&kind.setting())
                    .unwrap_or_else(|| kind.default_ceiling().as_secs());
                format!("{} {seconds}s", kind.name())
            })
            .collect::<Vec<_>>()
            .join(" · ")
        },
    );
    let _ = writeln!(
        out,
        "{:<28} {:>6} {:>7} {:>6} {:>11} {:>12}",
        "GOD", "QUEUED", "RUNNING", "PARKED", "TAKES(PASS)", "TIMEOUTS(1H)"
    );
    let cosmos = Cosmos::read_in(store, registry);
    for god in &cosmos.gods {
        let queued: usize = god.beings.iter().map(|being| being.queued).sum();
        let running = god
            .beings
            .iter()
            .filter(|being| being.status == "running")
            .count();
        let parked: usize = std::fs::read_to_string(god.root.join("workspace.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|state| {
                state["agents"].as_array().map(|agents| {
                    agents
                        .iter()
                        .map(|agent| agent["parked"].as_array().map_or(0, Vec::len))
                        .sum()
                })
            })
            .unwrap_or(0);
        let mine = |verb: &str, text: &str| text.starts_with(&format!("{verb} {}/", god.id));
        let takes = lines
            .iter()
            .filter(|(at, text)| last_pass.is_some_and(|pass| *at >= pass) && mine("take", text))
            .count();
        let timeouts = lines
            .iter()
            .filter(|(at, text)| {
                now.saturating_sub(*at) <= 3_600_000
                    && (mine("timeout", text)
                        || mine("failed", text)
                            && (text.contains("timed out") || text.contains("timeout")))
            })
            .count();
        let label: String = format!(
            "{} ({})",
            god.name,
            god.id
                .chars()
                .rev()
                .take(6)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        );
        let _ = writeln!(
            out,
            "{:<28} {:>6} {:>7} {:>6} {:>11} {:>12}",
            label.chars().take(28).collect::<String>(),
            queued,
            running,
            parked,
            takes,
            timeouts
        );
    }
    let gods: Vec<&crate::cosmos::God> = cosmos.gods.iter().map(|god| &**god).collect();
    let stalls = crate::stall::render(&gods, !crate::host::running().is_empty(), now, usize::MAX);
    if !stalls.is_empty() {
        let _ = write!(out, "\n{stalls}");
    }
    out
}

fn god_root_of(store: &std::path::Path, god: &str) -> std::path::PathBuf {
    store.join(god)
}

/// Apply the rites waiting in a God's own inbox, between its turns.
///
/// A rite for a God whose lock is held goes to that inbox, and only a window
/// used to drain it. A host running the God's beings holds the same lock, so
/// rites accepted while one of its turns ran waited for a window that never
/// came (observed: a Power's brief to its worker sat there for a whole run).
/// The caller holds the God's lock. What only a window can perform is put
/// back, in order; a rite that fails is dropped with its reason, as the host
/// drops a rite for a God that no longer exists, rather than retried forever.
/// Answers how many applied and why any failed.
/// Deliver a God's waiting letters and apply its waiting rites, logging
/// what happened. The caller holds the God's lock.
fn tend_inboxes(god_root: &std::path::Path, god_id: &str, log: &std::path::Path) {
    for name in keep_vigils(god_root) {
        note(log, &format!("vigil {god_id}/{name}: wakes for its watch"));
    }
    if !god_root.join("mail").join("inbox").is_dir()
        && !god_root.join("universe").join("inbox").is_dir()
    {
        return;
    }
    let delivered = crate::mail::drain_closed(god_root);
    if delivered > 0 {
        note(
            log,
            &format!("mail {god_id}: {delivered} letter(s) delivered"),
        );
    }
    let (applied, failed) = apply_waiting_rites(god_root);
    if applied > 0 || !failed.is_empty() {
        note(
            log,
            &format!(
                "rites {god_id}: {applied} applied{}",
                failed
                    .iter()
                    .map(|error| format!("; dropped: {error}"))
                    .collect::<String>()
            ),
        );
    }
}

/// Fire the vigils due in a God's workspace: a permanent being idle for its
/// interval is charged with its watch again, as the window does. Only the
/// window used to do this, so with it closed every watcher slept — the keep-
/// alive Abraxas builds for a person who is away never ran. A being with a
/// turn running or work queued, one in a paused or held branch, and every
/// being of a God with dispatch off are left alone. The caller holds the
/// God's lock. Answers who woke.
fn keep_vigils(god_root: &std::path::Path) -> Vec<String> {
    let path = god_root.join("workspace.json");
    let Some(mut state) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return Vec::new();
    };
    if state["dispatch_enabled"].as_bool() == Some(false) {
        return Vec::new();
    }
    let Some(agents) = state["agents"].as_array() else {
        return Vec::new();
    };
    let held = |id: u64| {
        let mut ancestor = Some(id);
        let mut seen = std::collections::BTreeSet::new();
        while let Some(current) = ancestor {
            if !seen.insert(current) {
                return true;
            }
            let Some(agent) = agents
                .iter()
                .find(|agent| agent["id"].as_u64() == Some(current))
            else {
                return true;
            };
            if agent["held"].as_bool() == Some(true) || agent["paused"].as_bool() == Some(true) {
                return true;
            }
            ancestor = agent["manager"].as_u64();
        }
        false
    };
    let now = crate::stamp();
    // A watch keeps its being's own time once anything above it is bent.
    let watch = crate::time::watch(god_root);
    let beings = watch
        .as_ref()
        .map(|_| crate::time::beings_of(agents))
        .unwrap_or_default();
    let due: Vec<u64> = agents
        .iter()
        .filter_map(|agent| {
            let id = agent["id"].as_u64()?;
            let vigil = crate::Vigil::restored(&agent["vigil"])?;
            let busy = blocking_status(god_root, agent)
                || agent["queue"]
                    .as_array()
                    .is_some_and(|queue| !queue.is_empty())
                || held(id);
            let due = match &watch {
                None => vigil.due(now, busy),
                Some(watch) => {
                    let chain = watch.chain(&beings, id);
                    !watch.reading(&chain, now).frozen()
                        && vigil.due_after(now, busy, watch.elapsed(&chain, vigil.last, now))
                }
            };
            due.then_some(id)
        })
        .collect();
    let mut woke = Vec::new();
    for id in due {
        let Some(agent) = state["agents"].as_array_mut().and_then(|agents| {
            agents
                .iter_mut()
                .find(|agent| agent["id"].as_u64() == Some(id))
        }) else {
            continue;
        };
        let Some(mut vigil) = crate::Vigil::restored(&agent["vigil"]) else {
            continue;
        };
        vigil.last = now;
        let charge = vigil.envelope();
        agent["vigil"] = vigil.saved();
        agent["on_vigil"] = true.into();
        if !agent["queue"].is_array() {
            agent["queue"] = json!([]);
        }
        if let Some(queue) = agent["queue"].as_array_mut() {
            queue.push(json!(charge));
        }
        if agent["status"].as_str() != Some("running") {
            agent["status"] = "queued".into();
        }
        woke.push(agent["name"].as_str().unwrap_or("?").to_string());
    }
    if !woke.is_empty() && crate::atomic_write(&path, &state.to_string()).is_err() {
        return Vec::new();
    }
    woke
}

fn apply_waiting_rites(god_root: &std::path::Path) -> (usize, Vec<String>) {
    let inbox = god_root.join("universe").join("inbox");
    if !inbox.is_dir() {
        return (0, Vec::new());
    }
    let mut applied = 0;
    let mut failed = Vec::new();
    let mut left = Vec::new();
    for rite in crate::delivery::collect(&inbox) {
        match crate::host::write_through(god_root, &rite) {
            Some(Ok(_)) => applied += 1,
            Some(Err(error)) => failed.push(format!("{} — {error}", rite.describe())),
            None => left.push(rite),
        }
    }
    if !left.is_empty() {
        let _ = crate::delivery::post(&inbox, &left);
    }
    (applied, failed)
}

/// How often a listener checks the wake signal, and the longest it goes
/// without re-reading its queues when no signal comes.
const LISTEN_TICK: std::time::Duration = std::time::Duration::from_millis(250);
const LISTEN_AT_MOST: std::time::Duration = std::time::Duration::from_secs(30);

/// Who in a pass is still working, so an idle God knows whether to wait.
///
/// A pass used to give each God its turns and end when the slowest finished.
/// A God with nothing queued at the start left at once, so a rite charging it
/// a minute later waited for every other God's turns: observed as an 85
/// minute pass during which newly accepted charges sat untouched. Now an idle
/// God listens while anyone else in the pass still works, and the pass ends
/// when everyone is idle at once. Nothing is spent while listening; turns
/// still obey [`calls_per_pass`]. A listener re-reads its queues when
/// [`crate::host::wake`] fires (every apply does) rather than on a timer, so
/// many idle Gods cost a stat each, not a Cosmos read each.
struct Listening {
    alive: std::sync::atomic::AtomicUsize,
    idle: std::sync::atomic::AtomicUsize,
    wake: std::path::PathBuf,
}

impl Listening {
    fn new(alive: usize, wake: std::path::PathBuf) -> Self {
        Self {
            alive: std::sync::atomic::AtomicUsize::new(alive),
            idle: std::sync::atomic::AtomicUsize::new(0),
            wake,
        }
    }

    fn busy(&self) -> usize {
        use std::sync::atomic::Ordering::SeqCst;
        self.alive
            .load(SeqCst)
            .saturating_sub(self.idle.load(SeqCst))
    }

    /// Mark the caller idle; answer whether to keep listening, after a sleep.
    fn wait(&self, idle: &mut bool) -> bool {
        if !*idle {
            *idle = true;
            self.idle.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        let seen = std::fs::read_to_string(&self.wake).unwrap_or_default();
        let began = std::time::Instant::now();
        while began.elapsed() < LISTEN_AT_MOST {
            // The signal first: the last worker can finish in the same tick
            // that charged this God, and leaving on "nobody busy" before
            // reading it would drop that charge until the next pass.
            if std::fs::read_to_string(&self.wake).unwrap_or_default() != seen {
                return true;
            }
            if self.busy() == 0 {
                return false;
            }
            std::thread::sleep(LISTEN_TICK);
        }
        true
    }

    /// The watcher starts idle: it is listening, never working.
    fn wait_start(&self, idle: &mut bool) {
        if *idle {
            self.idle.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn working(&self, idle: &mut bool) {
        if std::mem::take(idle) {
            self.idle.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn arrive(&self) {
        self.alive.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    fn leave(&self, idle: bool) {
        if idle {
            self.idle.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
        self.alive.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The stale `"running"` labels in every closed God of the store are
/// rewritten to `failed` — recovery by reconciliation instead of
/// archaeology: the same class of crash that wedged two gods' queues for a
/// day should clean itself up at the next startup sweep, not wait for a
/// person to notice.
pub fn sweep_corpses(
    store: &std::path::Path,
    registry: &Registry,
    within: &str,
    log: &std::path::Path,
) {
    let cosmos = Cosmos::read_in(store, registry);
    for god in &cosmos.gods {
        // A scoped host tends its own universes only: sweeping a neighbour's
        // gods would both break the scope promise and race the host that
        // does own them.
        if god.open || (!within.is_empty() && god.universe != within) {
            continue;
        }
        // Reconciliation edits the same file a visual workspace edits. The
        // lock makes a just-opened window win over this pass rather than
        // letting a stale snapshot race and overwrite its newer state.
        let Ok(_lock) = crate::workspace::Lock::acquire(&god.root) else {
            continue;
        };
        let path = god.root.join("workspace.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut state) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let agents = match state["agents"].as_array_mut() {
            Some(agents) => agents,
            None => continue,
        };
        let mut fixed = 0usize;
        let mut recovered = 0usize;
        let mut parked = 0usize;
        let mut changed = false;
        for agent in agents {
            let stale =
                agent["status"].as_str() == Some("running") && !blocking_status(&god.root, agent);
            if stale {
                agent["status"] = "failed".into();
                agent["runtime_pid"] = serde_json::Value::Null;
                fixed += 1;
                changed = true;
            }
            // A claimed head stays queued until its turn settles, so a turn
            // that died mid-way left its charge right where it was: it runs
            // again (a retry) unless a tool action already ran or the
            // retries are spent, and then it is parked with the reason.
            let claim = agent["dispatch_claim"]
                .as_u64()
                .and_then(|claim| usize::try_from(claim).ok())
                .unwrap_or(0);
            if stale && claim > 0 {
                let claimed: Vec<String> = agent["queue"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(claim)
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect();
                // A turn that died after tool actions ran did real work and
                // never reported it. Parking it lost the report; now the same
                // charge runs again, handed what already ran (see
                // `resumed_charge`), so it is completed rather than redone.
                let trace = agent["id"]
                    .as_u64()
                    .and_then(|id| {
                        std::fs::read_to_string(
                            god.root.join("headless").join(format!("{id}.trace")),
                        )
                        .ok()
                    })
                    .unwrap_or_default();
                let retries = agent["dispatch_retries"].as_u64().unwrap_or(0);
                if retries + 1 >= MAX_DISPATCH_RETRIES {
                    park(
                        agent,
                        &claimed,
                        &format!("interrupted {MAX_DISPATCH_RETRIES} times"),
                    );
                    parked += 1;
                } else {
                    agent["status"] = "queued".into();
                    agent["dispatch_retries"] = json!(retries + 1);
                    agent["dispatch_claim"] = 0.into();
                    if !trace.trim().is_empty() {
                        agent["interrupted_trace"] = trace_tail(&trace).into();
                    }
                    recovered += 1;
                }
                continue;
            }

            let failed = agent["status"].as_str() == Some("failed");
            let paused =
                agent["paused"].as_bool() == Some(true) || agent["held"].as_bool() == Some(true);
            let prompt = agent["last_prompt"]
                .as_str()
                .filter(|prompt| !prompt.trim().is_empty())
                .map(str::to_string);
            let replayable =
                if let (Some(id), Some(prompt)) = (agent["id"].as_u64(), prompt.as_deref()) {
                    if stale {
                        // A dead process with no recorded answer is replayable
                        // only when the empty trace proves it performed no tool.
                        replayable_turn(&god.root, id, prompt, true)
                    } else {
                        // A protocol failure is replayable only when the latest
                        // durable turn names this exact prompt and failed before
                        // any tool action ran.
                        failed_turn_is_replayable(&god.root, id, prompt)
                    }
                } else {
                    false
                };
            let retries = agent["dispatch_retries"].as_u64().unwrap_or(0);
            // A parked charge failed for good and is kept for a person; the
            // replay below is for turns that died before settling.
            let parked = prompt.as_deref().is_some_and(|prompt| {
                agent["parked"]
                    .as_array()
                    .and_then(|parked| parked.last())
                    .and_then(|last| last["charge"].as_str())
                    == Some(prompt)
            });
            let already_queued = prompt.as_deref().is_some_and(|prompt| {
                agent["queue"]
                    .as_array()
                    .and_then(|queue| queue.first())
                    .and_then(|entry| entry.as_str())
                    == Some(prompt)
            });
            if (stale || failed)
                && !paused
                && !parked
                && replayable
                && retries < MAX_DISPATCH_RETRIES
                && prompt.is_some()
            {
                if !already_queued {
                    let queue = agent
                        .get_mut("queue")
                        .and_then(|queue| queue.as_array_mut());
                    if let Some(queue) = queue {
                        queue.insert(0, json!(prompt.as_deref().unwrap_or_default()));
                    } else {
                        agent["queue"] = json!([prompt.as_deref().unwrap_or_default()]);
                    }
                    recovered += 1;
                }
                agent["status"] = "queued".into();
                agent["runtime_pid"] = serde_json::Value::Null;
                if !already_queued {
                    agent["dispatch_retries"] = json!(retries + 1);
                }
                changed = true;
            }
        }
        if changed && crate::atomic_write(&path, &state.to_string()).is_ok() {
            note(
                log,
                &format!(
                    "sweep {}: cleared {fixed} stale running label(s), requeued {recovered} safe failed \
                     turn(s), parked {parked}",
                    god.id
                ),
            );
        }
    }
}

/// Whether a charge has decayed, and how many of its duplicates decayed
/// with it: identical charges behind the head in the same queue, removed
/// now so no later pass answers them again for another turn's price.
/// Queues a day deep are mostly layered
/// "continue" notes, "manager done" tombstones and resumes of resumes —
/// repeats of what the head will already say — and each one would
/// otherwise buy a whole model turn. Adjacent duplicates only was too
/// narrow: the live case was 176 identical tombstones spaced apart by
/// other traffic, and every one of them was answered in full. The head
/// survives; duplicates within a short window are dropped with a line in
/// the log. Returns how many duplicates were dropped — `0` when nothing
/// decayed, so the caller's log line states real entries, not calls.
fn decayed(root: &std::path::Path, being: &str, message: &str) -> usize {
    let path = root.join("workspace.json");
    let Some(text) = std::fs::read_to_string(&path).ok() else {
        return 0;
    };
    let Ok(mut state) = serde_json::from_str::<serde_json::Value>(&text) else {
        return 0;
    };
    let Ok(id) = being.parse::<u64>() else {
        return 0;
    };
    let Some(agent) = state["agents"].as_array_mut().and_then(|agents| {
        agents
            .iter_mut()
            .find(|agent| agent["id"].as_u64() == Some(id))
    }) else {
        return 0;
    };
    let Some(queue) = agent.get_mut("queue").and_then(|q| q.as_array_mut()) else {
        return 0;
    };
    if queue.len() < 2 || queue.first().and_then(|h| h.as_str()) != Some(message) {
        return 0;
    }
    // A short window only: a duplicate far behind may be deliberate work
    // re-charged after the queue moved, and a whole-queue collapse would
    // eat it. A day-deep queue of layered tombstones has its repeats
    // packed within a few dozen entries of the head.
    let window = queue.len().min(1 + DUPLICATE_DECAY_WINDOW);
    let dropped = queue[1..window]
        .iter()
        .filter(|entry| entry.as_str() == Some(message))
        .count();
    if dropped == 0 {
        return 0;
    }
    let mut kept: Vec<serde_json::Value> = Vec::with_capacity(queue.len() - dropped);
    kept.push(queue.remove(0));
    for (index, entry) in queue.drain(..).enumerate() {
        if index < DUPLICATE_DECAY_WINDOW && entry.as_str() == Some(message) {
            continue;
        }
        kept.push(entry);
    }
    *queue = kept;
    if crate::atomic_write(&path, &state.to_string()).is_ok() {
        dropped
    } else {
        0
    }
}

/// How far behind the head a duplicate may sit and still decay with it —
/// deep enough for a day of layered tombstones, shallow enough to leave
/// deliberate re-charges alone.
const DUPLICATE_DECAY_WINDOW: usize = 24;

/// How many times one charge may be taken again after a recoverable failure
/// (a timeout, a rate limit, a connection drop, or a protocol stall) before
/// it is allowed to rest as `failed`. A flaky wire must not silently eat a
/// charge — but a permanently broken mind must not buy a failing turn every
/// pass forever.
pub const MAX_DISPATCH_RETRIES: u64 = 3;

/// Whether a turn failed because its mind cannot be reached at all — before
/// any model call or tool action — rather than in the work.
fn unreachable_mind(error: &str) -> bool {
    let lower = error.to_lowercase();
    [
        "api_key is not set",
        "model not found",
        "no such model",
        "unknown model",
        "is not a valid model",
        "http 404",
    ]
    .iter()
    .any(|mark| lower.contains(mark))
}

/// How long a charge rests after its `retries`th failure before the same
/// charge is taken again: doubling from [`RETRY_BACKOFF`] up to
/// [`MAX_RETRY_BACKOFF`], so a wire that stays down is not hammered every pass.
fn retry_backoff(retries: u64) -> std::time::Duration {
    let doublings = u32::try_from(retries.saturating_sub(1))
        .unwrap_or(u32::MAX)
        .min(16);
    (RETRY_BACKOFF * 2u32.pow(doublings)).min(MAX_RETRY_BACKOFF)
}

/// The other minds a charge may be answered on when its own cannot answer:
/// its God's, then this machine's — each live, each named once, never the
/// mind that just failed.
fn alternate_minds(cosmos: &Cosmos, god_id: &str, failed: &str) -> Vec<String> {
    let lord = cosmos
        .gods
        .iter()
        .find(|god| god.id == god_id)
        .and_then(|god| god.being("0"))
        .map(|lord| lord.model.trim().to_string());
    let mut minds: Vec<String> = Vec::new();
    for mind in lord
        .into_iter()
        .chain([kaos_agent::provider::global_model()])
    {
        let mind = mind.trim().to_string();
        let live =
            kaos_agent::provider::Spec::parse(&mind).kind != kaos_agent::provider::Kind::Simulated;
        if !mind.is_empty() && mind != failed && live && !minds.contains(&mind) {
            minds.push(mind);
        }
    }
    minds
}

/// The charge an alternate mind is handed after `primary` failed mid-turn,
/// with `trace` the tool actions the failed attempt already ran.
///
/// The stalled attempt's tool work is real — files were written, commands
/// ran — so the alternate is told what ran and continues from it rather than
/// redoing it or losing it.
fn charge_for_alternate(message: &str, trace: &str) -> String {
    const CARRIED: usize = 4_000;
    let trace = trace.trim();
    if trace.is_empty() {
        return message.to_string();
    }
    let tail: String = {
        let chars: Vec<char> = trace.chars().collect();
        chars[chars.len().saturating_sub(CARRIED)..]
            .iter()
            .collect()
    };
    format!(
        "{message}\n\nA previous attempt at this charge stalled on its model's wire after \
         these tool actions had already run. Their effects are real: continue from their \
         results, do not redo them.\n{tail}"
    )
}

/// How much of an interrupted turn's trace its re-run is handed.
const RESUMED_TRACE: usize = 4_000;

/// The tail of a trace that a re-run is handed.
fn trace_tail(trace: &str) -> String {
    let chars: Vec<char> = trace.trim().chars().collect();
    chars[chars.len().saturating_sub(RESUMED_TRACE)..]
        .iter()
        .collect()
}

/// The charge a being's next turn is handed: `message` itself, or — when its
/// last turn on it was interrupted after tool actions ran — `message` with
/// those actions, so the re-run completes the work and reports it instead of
/// redoing it or losing it. Writes report their receipts (bytes and sha256
/// read back from disk) in the trace, so the re-run can check them.
fn resumed_charge(root: &std::path::Path, being: &str, message: &str) -> String {
    let trace = std::fs::read_to_string(root.join("workspace.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|state| {
            let id = being.parse::<u64>().ok()?;
            state["agents"]
                .as_array()?
                .iter()
                .find(|agent| agent["id"].as_u64() == Some(id))?["interrupted_trace"]
                .as_str()
                .map(str::to_string)
        })
        .unwrap_or_default();
    if trace.trim().is_empty() {
        return message.to_string();
    }
    format!(
        "{message}\n\nAN EARLIER TURN ON THIS CHARGE WAS INTERRUPTED after these tool actions had \
         already run. Their effects are real and on disk: check them against their receipts, \
         finish what is left, and report — do not redo them.\n{trace}"
    )
}

/// Whether a failed ask is answered on an alternate mind within the same turn:
/// a mind this machine cannot reach, or a wire that stalled. A turn that ran
/// out of its own budget is the work's, not the wire's, whatever its last
/// words were.
fn reroutable(error: &str) -> bool {
    unreachable_mind(error) || (transient(error) && !error.starts_with("turn incomplete"))
}

/// Ask `primary`; when it fails in a way an alternate can answer, ask each of
/// `alternates` in turn. `rerouted(failed, error, next)` hears every move.
fn answer_with_fallback(
    primary: &str,
    alternates: &[String],
    mut ask: impl FnMut(&str) -> Result<String, String>,
    mut rerouted: impl FnMut(&str, &str, &str),
) -> Result<String, String> {
    let mut mind = primary;
    let mut answer = ask(mind);
    for next in alternates {
        match &answer {
            Err(error) if reroutable(error) => {
                rerouted(mind, error, next);
                mind = next;
                answer = ask(mind);
            }
            _ => break,
        }
    }
    answer
}

/// Whether a dispatch failure is the kind worth taking again: the wire, not
/// the work. An attunement to an offline mind, or a binary built without
/// the `api` feature, is a decision — not a hiccup — and is left where it
/// fell.
fn transient(error: &str) -> bool {
    let lower = error.to_lowercase();
    [
        "timed out",
        "timeout",
        "rate limit",
        "429",
        "502",
        "503",
        "504",
        "connection",
        "temporarily",
        "try again",
    ]
    .iter()
    .any(|mark| lower.contains(mark))
}

/// Whether a failure is the account's, which only a person can fix: out of
/// credits, or a key the provider refuses. Measured on the live store: 853 of
/// the last 1,144 failures were HTTP 402, each taken three times over.
fn needs_a_person(error: &str) -> bool {
    let lower = error.to_lowercase();
    ["http 401", "http 402", "http 403", "insufficient credits"]
        .iter()
        .any(|mark| lower.contains(mark))
}

/// Whether a failure can never be fixed by running the same charge again.
///
/// The host's attempt bound is keyed on the charge's own digest, so the retry
/// below rebuilds the same operation id — already at the bound, because a
/// refused attempt is never journaled — and is refused identically. Retrying it
/// spends all three rounds to reach the same park; measured live, one such
/// charge re-took itself every 60s and wedged the being. A person must reword
/// the charge, which changes the digest and so the id.
fn hopeless_retry(error: &str) -> bool {
    error.contains("exceeds the host bound of")
}

/// How a dispatched turn settled its claimed charge.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Settled {
    /// It answered: the charge left the queue.
    Done,
    /// It failed and the same charge stays at the head for the next pass;
    /// this many failures so far.
    Retry(u64),
    /// It failed for the last time: the charge left the queue for the
    /// being's `parked` list, with the reason.
    Parked(String),
}

/// Remove the claimed items from a being's queue: the head when it still is
/// them, else each one where it now sits.
fn pop_claimed(agent: &mut serde_json::Value, claimed: &[String]) -> Vec<String> {
    let Some(queue) = agent
        .get_mut("queue")
        .and_then(|queue| queue.as_array_mut())
    else {
        return Vec::new();
    };
    let mut popped = Vec::new();
    for item in claimed {
        if let Some(at) = queue.iter().position(|saved| saved.as_str() == Some(item)) {
            queue.remove(at);
            popped.push(item.clone());
        }
    }
    agent["queue_batch"] = 0.into();
    agent["batch_next_turn"] = false.into();
    popped
}

/// Move the claimed items to the being's `parked` list with a visible reason
/// and leave the being `failed`: a charge that will not run is kept where a
/// person can see it, never dropped.
fn park(agent: &mut serde_json::Value, claimed: &[String], reason: &str) {
    let popped = pop_claimed(agent, claimed);
    if !agent["parked"].is_array() {
        agent["parked"] = json!([]);
    }
    if let Some(parked) = agent["parked"].as_array_mut() {
        parked.push(json!({
            "charge": popped.join("\n\n"),
            "reason": reason,
            "at": crate::stamp(),
        }));
    }
    agent["parked_reason"] = reason.into();
    agent["status"] = "failed".into();
    agent["dispatch_claim"] = 0.into();
    // The being's next charge gets its own retries; the parked one is never
    // replayed (see `sweep_corpses`).
    agent["dispatch_retries"] = 0.into();
}

/// Persist the runtime outcome in the same conversation the visual host reads.
///
/// The claimed items left the queue only if the turn answered. A failed turn
/// leaves them at the head and counts a retry, so the next pass runs the SAME
/// charge — retried, never re-derived. The [`MAX_DISPATCH_RETRIES`]th failure
/// parks it with its reason. So does a failure that is not the wire's after
/// the turn's trace shows a tool action ran: repeating an uncertain write is
/// not automatic recovery.
#[allow(clippy::too_many_arguments)]
fn complete_turn(
    root: &std::path::Path,
    catalogue: &std::path::Path,
    god_id: &str,
    god_name: &str,
    universe: &str,
    being: &str,
    claimed: &[String],
    answer: &Result<String, String>,
) -> Result<(Option<String>, Settled), String> {
    let message = claimed.join("\n\n");
    let message = message.as_str();
    let path = root.join("workspace.json");
    let mut state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let id = being.parse::<u64>().map_err(|e| e.to_string())?;
    let cwd = state["cwd"].as_str().unwrap_or_default().to_string();
    let session_path = root.join("sessions").join(format!("{id}.session"));
    let trace = std::fs::read_to_string(root.join("headless").join(format!("{id}.trace")))
        .unwrap_or_default();
    let acted = !trace.trim().is_empty();
    let (parent, role, name, status, settle, quiet_vigil, embedded, saved, model) = {
        let agent = state["agents"]
            .as_array_mut()
            .and_then(|agents| agents.iter_mut().find(|a| a["id"].as_u64() == Some(id)))
            .ok_or("being disappeared during its turn")?;
        let retries = agent["dispatch_retries"].as_u64().unwrap_or(0);
        let outcome = match answer {
            Ok(_) => {
                pop_claimed(agent, claimed);
                agent["status"] = "done".into();
                agent["dispatch_retries"] = 0.into();
                if let Some(fields) = agent.as_object_mut() {
                    fields.remove("parked_reason");
                }
                Settled::Done
            }
            // Waiting will not fix a refused account, and three rounds of it
            // hid the one thing the person has to act on.
            Err(error) if needs_a_person(error) => {
                let reason = format!("needs you: {}", error.chars().take(200).collect::<String>());
                park(agent, claimed, &reason);
                Settled::Parked(reason)
            }
            // The bound is keyed on the charge digest, so the same text is
            // refused identically however often it is taken. Park it for a
            // person to reword rather than spending three rounds to say so.
            Err(error) if hopeless_retry(error) => {
                let reason = format!(
                    "needs a reworded charge: {}",
                    error.chars().take(200).collect::<String>()
                );
                park(agent, claimed, &reason);
                Settled::Parked(reason)
            }
            Err(error) if acted && !transient(error) => {
                let reason = format!(
                    "failed after tool actions ran, so it is not replayed automatically: {}",
                    error.chars().take(200).collect::<String>()
                );
                park(agent, claimed, &reason);
                Settled::Parked(reason)
            }
            Err(error) if retries + 1 >= MAX_DISPATCH_RETRIES => {
                let reason = format!(
                    "failed {MAX_DISPATCH_RETRIES} times: {}",
                    error.chars().take(200).collect::<String>()
                );
                park(agent, claimed, &reason);
                Settled::Parked(reason)
            }
            Err(_) => {
                // The claimed items never left the queue: the same charge
                // runs again next pass.
                agent["status"] = "idle".into();
                agent["dispatch_retries"] = json!(retries + 1);
                Settled::Retry(retries + 1)
            }
        };
        agent["dispatch_claim"] = 0.into();
        agent["runtime_pid"] = serde_json::Value::Null;
        // A charge that runs again after tool actions ran — a timeout, a
        // wire that stalled — is handed what already ran; one that settled
        // is done with it.
        match (&outcome, acted) {
            (Settled::Retry(_), true) => agent["interrupted_trace"] = trace_tail(&trace).into(),
            (Settled::Retry(_), false) => {}
            _ => {
                if let Some(fields) = agent.as_object_mut() {
                    fields.remove("interrupted_trace");
                }
            }
        }
        let quiet_vigil = agent["on_vigil"].as_bool() == Some(true)
            && answer.as_ref().is_ok_and(|text| crate::Vigil::quiet(text));
        agent["on_vigil"] = false.into();
        (
            agent["manager"].as_u64(),
            agent["role"].as_str().unwrap_or("worker").to_string(),
            agent["name"].as_str().unwrap_or(being).to_string(),
            agent["status"].as_str().unwrap_or("done").to_string(),
            outcome,
            quiet_vigil,
            agent.get("session").is_some(),
            agent["session"]
                .as_str()
                .map(str::to_string)
                .or_else(|| std::fs::read_to_string(&session_path).ok()),
            agent["model"].as_str().unwrap_or("").to_string(),
        )
    };
    let settled = !matches!(settle, Settled::Retry(_));
    let mut session = saved
        .as_deref()
        .and_then(|s| kaos_core::sessions::Session::decode(s).ok())
        .unwrap_or_else(|| kaos_core::sessions::Session::new(&model, cwd));
    session.push(kaos_core::sessions::Role::User, message);
    session.push(
        kaos_core::sessions::Role::Model,
        match answer {
            Ok(text) => text.clone(),
            Err(error) => format!("Turn failed: {error}"),
        },
    );
    if let Some(turn) = session.turns.last_mut() {
        // What it said, then what it ran: the window shows a being's turn from
        // this record, and these are the lines a chat shows while it works.
        let said = std::fs::read_to_string(root.join("headless").join(format!("{id}.narration")))
            .unwrap_or_default();
        turn.trace = kaos_core::sessions::bounded_trace(&if said.trim().is_empty() {
            trace.clone()
        } else {
            format!("{}\n\n{trace}", said.trim_end())
        });
    }
    crate::atomic_write(&session_path, &session.encode())?;
    if embedded {
        let agent = state["agents"]
            .as_array_mut()
            .and_then(|agents| agents.iter_mut().find(|a| a["id"].as_u64() == Some(id)))
            .ok_or("being disappeared while saving its turn")?;
        agent["session"] = session.encode().into();
    }
    let outcome = match answer {
        Ok(text) => text.as_str(),
        Err(error) => error.as_str(),
    };
    let mut woken_parent = None;
    if settled && !quiet_vigil {
        if let Some(parent) = parent {
            let report = format!(
                "REPORT FROM {role} {id} ({name}) · {status}\n\n{outcome}\n\nReview this evidence, coordinate any remaining work, and report upward."
            );
            let manager = state["agents"]
                .as_array_mut()
                .and_then(|agents| {
                    agents
                        .iter_mut()
                        .find(|agent| agent["id"].as_u64() == Some(parent))
                })
                .ok_or("the reporting being's manager disappeared")?;
            if !manager["queue"].is_array() {
                manager["queue"] = json!([]);
            }
            let queue = manager["queue"].as_array_mut().unwrap();
            if queue
                .last()
                .and_then(|message| message.as_str())
                .is_some_and(|message| message.starts_with("REPORT FROM "))
            {
                let previous = queue
                    .last()
                    .and_then(|message| message.as_str())
                    .unwrap()
                    .to_owned();
                *queue.last_mut().unwrap() = json!(format!("{previous}\n\n---\n\n{report}"));
            } else {
                queue.push(json!(report));
            }
            if !matches!(
                manager["status"].as_str(),
                Some("running" | "paused" | "stopped")
            ) {
                manager["status"] = "queued".into();
            }
            woken_parent = Some(parent.to_string());
        }
    }
    crate::atomic_write(&path, &state.to_string())?;
    let kind = crate::upward::completion_kind(&status, outcome);
    // Every report rises to Abraxas: stewardship is a record, not a gate.
    if settled && !quiet_vigil && parent.is_none() {
        let catalog = crate::Catalog::open_in(catalogue)?;
        let multiverse = catalog.home_of(god_id);
        crate::upward::post(
            catalogue,
            god_id,
            god_name,
            &multiverse.id,
            universe,
            kind,
            outcome,
        )?;
    }
    Ok((woken_parent, settle))
}

/// The head of a being's queue in its God's workspace, or `None` when there
/// is none. The snapshot counted the queue; this is where its text lives.
fn queue_head(root: &std::path::Path, being: &str) -> Option<Vec<String>> {
    let path = root.join("workspace.json");
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
    let id = being.parse::<u64>().ok()?;
    let agent = state["agents"]
        .as_array()?
        .iter()
        .find(|agent| agent["id"].as_u64() == Some(id))?;
    let count = planned_batch(agent);
    if count == 0 {
        return None;
    }
    agent["queue"]
        .as_array()?
        .iter()
        .take(count)
        .map(|message| message.as_str().map(str::to_owned))
        .collect()
}

/// Claim the head of a being's queue for a turn, when it is still
/// `messages`: the being is marked running with this process's pid and the
/// claim's size, and the items STAY queued until the turn settles (see
/// [`complete_turn`]). False when the queue moved under the reader — the
/// workspace was written while the pass was deciding — in which case the
/// charge is left for the next snapshot to see whole.
fn claim_queue_head(root: &std::path::Path, being: &str, messages: &[String]) -> bool {
    let path = root.join("workspace.json");
    let Some(text) = std::fs::read_to_string(&path).ok() else {
        return false;
    };
    let Ok(mut state) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    let Ok(id) = being.parse::<u64>() else {
        return false;
    };
    if state["dispatch_enabled"].as_bool() == Some(false)
        || crate::workspace::background_turn_pending(root, id)
    {
        return false;
    }
    let mut ancestor = Some(id);
    let mut seen = std::collections::BTreeSet::new();
    while let Some(current) = ancestor {
        if !seen.insert(current) {
            return false;
        }
        let Some(agent) = state["agents"]
            .as_array()
            .and_then(|agents| agents.iter().find(|a| a["id"].as_u64() == Some(current)))
        else {
            return false;
        };
        if agent["held"].as_bool() == Some(true)
            || agent["paused"].as_bool() == Some(true)
            || current == id && blocking_status(root, agent)
        {
            return false;
        }
        ancestor = agent["manager"].as_u64();
    }
    let Some(agent) = state["agents"].as_array_mut().and_then(|agents| {
        agents
            .iter_mut()
            .find(|agent| agent["id"].as_u64() == Some(id))
    }) else {
        return false;
    };
    if messages.is_empty() || planned_batch(agent) != messages.len() {
        return false;
    }
    let Some(queue) = agent.get("queue").and_then(|queue| queue.as_array()) else {
        return false;
    };
    if queue.len() < messages.len()
        || !queue
            .iter()
            .zip(messages)
            .all(|(saved, expected)| saved.as_str() == Some(expected))
    {
        return false;
    }
    agent["dispatch_claim"] = messages.len().into();
    agent["last_prompt"] = messages.join("\n\n").into();
    agent["status"] = "running".into();
    agent["runtime_pid"] = std::process::id().into();
    // The trace is the evidence a failure is judged by — whether a tool ran —
    // so it starts empty for every claim, including one that fails before
    // its mind is ever asked.
    let trace = root.join("headless").join(format!("{id}.trace"));
    if crate::atomic_write(&trace, "").is_err() {
        return false;
    }
    crate::atomic_write(&path, &state.to_string()).is_ok()
}

/// The charges in one store that this host should take: beings with work
/// queued and no turn running, in Gods no window holds open.
///
/// A God a window has open is that window's to drive — the snapshot cannot
/// see its queues move while it runs, and dispatching under a live editor
/// would double turns. A being mid-turn is left alone for the same reason:
/// its queued work is its next turn's. `dispatch_enabled` off in the
/// workspace means the person holding that God asked for no automatic
/// dispatch, and that ask outranks any host.
///
/// A `running` label is only trusted when it carries a live `runtime_pid`
/// — the same rule `workspace::resume` trusts — so a crash mid-turn, which
/// leaves a `running` label and a null pid behind, cannot stop a being's
/// queue forever.
pub fn take(cosmos: &Cosmos) -> Vec<(String, String, String)> {
    let mut taken = Vec::new();
    for god in &cosmos.gods {
        // Held by a window, or wanted by one that is waiting to open it.
        if god.open || crate::workspace::open_wanted(&god.root) {
            continue;
        }
        for being in owed(god) {
            taken.push((god.id.clone(), being, god.universe.clone()));
        }
    }
    taken
}

/// The beings of `god` with work queued and no turn running, whoever holds
/// its lock: [`take`] without the "open" test, for the host thread that
/// holds the lock itself while its lanes run.
fn owed(god: &crate::cosmos::God) -> Vec<String> {
    owed_with(god, |_, _| {})
}

/// Read live labels and queue priorities from the same snapshot. Recheck
/// the head under the writer lock before claiming, as before.
fn owed_with(
    god: &crate::cosmos::God,
    mut ready: impl FnMut(&str, &serde_json::Value),
) -> Vec<String> {
    if god.beings.iter().all(|being| being.queued == 0) {
        return Vec::new();
    }
    let Some(state) = std::fs::read_to_string(god.root.join("workspace.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return Vec::new();
    };
    if state["dispatch_enabled"].as_bool() == Some(false) {
        return Vec::new();
    }
    let agents: std::collections::BTreeMap<_, _> = state["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|agent| Some((agent["id"].as_u64()?, agent)))
        .collect();
    let by_id: std::collections::BTreeMap<_, _> =
        god.beings.iter().map(|being| (being.id, being)).collect();
    // A being whose time stands frozen takes no turn; its charges wait.
    let watch = crate::time::watch(&god.root);
    let tree: Vec<(u64, String, Option<u64>)> = god
        .beings
        .iter()
        .map(|being| (being.id, being.name.clone(), being.manager))
        .collect();
    let now = crate::stamp();
    let frozen = |id: u64| {
        watch
            .as_ref()
            .is_some_and(|watch| watch.reading(&watch.chain(&tree, id), now).frozen())
    };
    let mut owed = Vec::new();
    for being in &god.beings {
        // Mid-turn is a turn in flight, not the word "running": a label
        // with no live pid behind it is a corpse and must not block the
        // queue. `busy` also covers a non-empty queue, which is exactly
        // the work being looked for.
        if being.queued == 0 {
            continue;
        }
        let Some(agent) = agents.get(&being.id) else {
            continue;
        };
        if blocking_status(&god.root, agent) {
            continue;
        }
        let mut ancestor = Some(being.id);
        let mut seen = std::collections::BTreeSet::new();
        let mut held = false;
        while let Some(id) = ancestor {
            if !seen.insert(id) {
                held = true;
                break;
            }
            let Some(parent) = by_id.get(&id) else {
                held = true;
                break;
            };
            if parent.paused || parent.held {
                held = true;
                break;
            }
            ancestor = parent.manager;
        }
        if !held
            && !frozen(being.id)
            && !crate::workspace::background_turn_pending(&god.root, being.id)
        {
            let id = being.id.to_string();
            ready(&id, agent);
            owed.push(id);
        }
    }
    owed
}

#[cfg(test)]
mod tests {
    /// A host-bound refusal is terminal: the charge digest is in the operation
    /// id, so replaying the same text rebuilds the same id at the same bound.
    #[test]
    fn a_host_bound_refusal_is_not_replayed() {
        assert!(hopeless_retry(
            "the dispatch was refused by the protocol: attempt 9 \
             exceeds the host bound of 8 for operation dispatch/4/2d73eb510cb75c4c"
        ));
        // An ordinary wire failure is still flaky and may be replayed.
        assert!(!hopeless_retry("bad json: timed out reading response"));
        assert!(!hopeless_retry("openrouter: HTTP 402"));
    }

    /// The smallest assignment a test can build, for the framework-split
    /// predicate below.
    fn test_assignment() -> Assignment {
        Assignment {
            task: String::new(),
            role: String::new(),
            message: String::new(),
            model: "sim".into(),
            being_name: "Fixer".into(),
            god_name: "Ledger".into(),
            cwd: std::env::temp_dir(),
            root: std::env::temp_dir(),
            id: 7,
            hints: None,
            team: Vec::new(),
            peers: Vec::new(),
            pleroma: None,
            kind: crate::turn_ladder::TurnKind::Build,
        }
    }

    #[test]
    fn role_and_lordship_pick_the_framework_not_the_turn_kind() {
        // A God's agent-0 always carries the whole framework.
        let full_for_lord = Assignment {
            role: String::new(),
            id: 0,
            ..test_assignment()
        };
        assert!(system_teaches_framework(&full_for_lord));

        // A Rebis-program worker carries it; a plain worker does not,
        // whatever its turn kind — a build worker authors no rites either.
        let full_for_program = Assignment {
            role: "program".into(),
            id: 7,
            ..test_assignment()
        };
        assert!(system_teaches_framework(&full_for_program));
        let core_for_builder = Assignment {
            role: String::new(),
            id: 7,
            ..test_assignment()
        };
        assert!(!system_teaches_framework(&core_for_builder));
    }

    #[test]
    fn headless_answers_rise_through_manager_then_abraxas() {
        let base = std::env::temp_dir().join(format!("kaos-headless-upward-{}", crate::stamp()));
        let root = base.join("god").join("a1b2");
        let catalogue = base.join("god").join(".universe");
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        std::fs::create_dir_all(root.join("headless")).unwrap();
        crate::atomic_write(
            &root.join("workspace.json"),
            &json!({
                "cwd":base,
                "agents":[
                    {"id":0,"name":"Ledger","role":"manager","manager":null,"status":"idle","queue":[],"model":"sim"},
                    {"id":1,"name":"Scribe","role":"worker","manager":0,"status":"running","queue":[],"model":"sim"}
                ]
            })
            .to_string(),
        )
        .unwrap();

        complete_turn(
            &root,
            &catalogue,
            "a1b2",
            "Ledger",
            "origin",
            "1",
            &["Check release".to_string()],
            &Ok("17 checks passed".into()),
        )
        .unwrap();
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("workspace.json")).unwrap())
                .unwrap();
        let manager = state["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["id"] == 0)
            .unwrap();
        assert!(manager["queue"][0]
            .as_str()
            .unwrap()
            .contains("17 checks passed"));
        assert!(crate::upward::drain(&catalogue).is_empty());

        complete_turn(
            &root,
            &catalogue,
            "a1b2",
            "Ledger",
            "origin",
            "0",
            &["Synthesize".to_string()],
            &Ok("Release is ready. Proceed?".into()),
        )
        .unwrap();
        let message = crate::upward::drain(&catalogue)
            .into_iter()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(message.kind, "question");
        assert_eq!(message.from_god, "a1b2");
        assert!(message.text.contains("Proceed?"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn delivery_retrieves_old_evidence_using_the_charge() {
        use kaos_core::sessions::{Role, Session, Store};
        let root = std::env::temp_dir().join(format!("kaos-delivery-symbols-{}", crate::stamp()));
        let mut session = Session::new("test", ".");
        session.id = "7".into();
        for i in 0..200 {
            session.push(
                Role::User,
                format!("Unrelated inventory {i}: {}", "log sample ".repeat(80)),
            );
        }
        session.turns[30].text = format!(
            "{}\nThe restoration owner is Lucia Costa.\n{}",
            "trace ".repeat(1800),
            "other trace ".repeat(1800)
        );
        Store::new(root.join("sessions")).save(&session).unwrap();
        let assignment = super::Assignment {
            task: String::new(),
            role: String::new(),
            message: "Who is the restoration owner?".into(),
            model: "simulated".into(),
            being_name: "test".into(),
            god_name: "test".into(),
            cwd: root.clone(),
            root: root.clone(),
            id: 7,
            hints: None,
            team: Vec::new(),
            peers: Vec::new(),
            pleroma: None,
            kind: crate::turn_ladder::TurnKind::Build,
        };
        let prompt = assignment.user();
        assert!(prompt.contains("Lucia Costa"), "{prompt}");
        assert!(prompt.contains("SYMBOLS"));
        assert!(prompt.ends_with("Answer the charge."));
        assert_eq!(
            Store::new(root.join("sessions"))
                .load("7")
                .unwrap()
                .turns
                .len(),
            200
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    use super::*;
    use crate::cosmos::God;
    use crate::universes::Registry;
    use serde_json::json;

    #[test]
    fn accepted_resume_runs_tools_without_a_window_and_saves_the_turn() {
        use crate::delivery::Host;
        use kaos_agent::conductor::{Conductor, ScriptedChat};
        let root = std::env::temp_dir().join(format!("kaos-headless-resume-{}", crate::stamp()));
        let store = root.join("god");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let universe = registry.active();
        registry.place("d15d", &universe).unwrap();
        // Empty the stale corpse's queue: this test is about being 1's
        // resume, and the corpse must not add a second dispatch to it.
        let path = god_root.join("workspace.json");
        let mut quiet: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        quiet["agents"][4]["queue"] = json!([]);
        crate::atomic_write(&path, &quiet.to_string()).unwrap();
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["cwd"] = root.display().to_string().into();
        state["agents"][1]["status"] = "interrupted".into();
        state["agents"][1]["paused"] = true.into();
        state["agents"][1]["held"] = true.into();
        state["agents"][1]["queue"] = json!([]);
        state["agents"][1]["model"] = "ollama:qwen".into();
        state["agents"][1]["last_prompt"] = "write evidence and verify it".into();
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let mut host = crate::host::Background {
            store: store.clone(),
            cwd: root.clone(),
            cosmos: &cosmos,
            registry_root: registry.root.clone(),
            founded: Vec::new(),
        };
        let attune = crate::Rite::Attune {
            god: "d15d".into(),
            being: "1".into(),
            model: "codex:luna".into(),
        };
        host.god_rite("d15d", &attune).unwrap();
        let rite = crate::Rite::Resume {
            god: "d15d".into(),
            being: "1".into(),
        };
        host.god_rite("d15d", &rite).unwrap();
        host.god_rite("d15d", &rite).unwrap(); // retrying delivery does not double the queue
                                               // A saved running label without a writer or live runtime is stale.
        let mut stale: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        stale["agents"][1]["status"] = "running".into();
        crate::atomic_write(&path, &stale.to_string()).unwrap();
        host.god_rite("d15d", &rite).unwrap();
        assert!(crate::delivery::collect(&god_root.join("universe/inbox")).is_empty());
        let runs = pass_with(
            &registry,
            &store,
            &universe.id,
            |world, universe, god, being, message| {
                // The manager reading the report in the same pass.
                if being == "0" {
                    return answered(world, universe, god, being, message);
                }
                assert!(
                    crate::workspace::Lock::acquire(&god_root).is_err(),
                    "the runtime owns the writer lock for the whole turn"
                );
                let assignment = assignment(world, god, being, message).unwrap();
                assert_eq!(assignment.model, "codex:luna");
                assert!(!assignment.system().contains("no tools here"));
                let mut agent = Conductor::new(&assignment.cwd);
                agent.system_appendix = Some(assignment.system());
                let mind = ScriptedChat::new(vec![
                    "<act tool=\"bash\"><cmd>printf verified > evidence.txt</cmd></act>",
                    "<act tool=\"read_file\"><path>evidence.txt</path></act>",
                    "<act tool=\"finish\"><message>Evidence written and verified.</message></act>",
                ]);
                let turn = agent.run(&assignment.user(), &mind, |_| {});
                assert!(turn.finished);
                Dispatch {
                    god: god.into(),
                    being: being.into(),
                    model: "scripted".into(),
                    message: message.into(),
                    answer: Ok(turn.final_message),
                }
            },
        );
        assert_eq!(runs.iter().filter(|run| run.being == "1").count(), 1);
        assert_eq!(
            std::fs::read_to_string(root.join("evidence.txt")).unwrap(),
            "verified"
        );
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(state["agents"][1]["status"], "done");
        assert!(state["agents"][1]["queue"].as_array().unwrap().is_empty());
        let session = kaos_core::sessions::Session::decode(
            &std::fs::read_to_string(god_root.join("sessions/1.session")).unwrap(),
        )
        .unwrap();
        assert_eq!(session.turns.len(), 2);
        assert!(session.turns[1].text.contains("verified"));
        assert!(crate::workspace::Lock::acquire(&god_root).is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Three workers of one God each queued: their turns overlap, as the
    /// window runs them, instead of each waiting out the one before. Each
    /// scripted turn waits until all three are in flight; serial turns would
    /// never meet and every one would time out.
    #[test]
    fn a_gods_beings_run_side_by_side_in_lanes() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-lanes-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "c4c4", json!(["scribe's charge"]));
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][4]["queue"] = json!(["stale's charge"]);
        state["agents"][5]["queue"] = json!(["third's charge"]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let in_flight = std::sync::atomic::AtomicUsize::new(0);
        let met = std::sync::atomic::AtomicUsize::new(0);
        // Explicit parallel tuning: the default engine is sequential, while
        // parallel lanes remain a measured option for independent beings.
        let runs = pass_tuned(
            &registry,
            &store,
            &origin.id,
            Tuning {
                budget: calls_per_pass(),
                max_in_flight: 8,
                slow_after: slow_after(),
            },
            |world, universe, god, being, message| {
                if being != "0" {
                    use std::sync::atomic::Ordering::SeqCst;
                    in_flight.fetch_add(1, SeqCst);
                    let began = std::time::Instant::now();
                    while in_flight.load(SeqCst) < 3
                        && began.elapsed() < std::time::Duration::from_secs(5)
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    if in_flight.load(SeqCst) >= 3 {
                        met.fetch_add(1, SeqCst);
                    }
                }
                answered(world, universe, god, being, message)
            },
        );
        assert_eq!(
            met.into_inner(),
            3,
            "all three workers were in flight together: {runs:?}"
        );
        // One manager turn reads the three reports, gathered.
        let manager: Vec<_> = runs.iter().filter(|run| run.being == "0").collect();
        assert_eq!(manager.len(), 1, "{runs:?}");
        assert_eq!(
            manager[0].message.matches("REPORT FROM worker").count(),
            3,
            "{runs:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// `lanes: 1` in a God's workspace is the old host: one turn at a time.
    #[test]
    fn one_lane_keeps_a_gods_turns_serial() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-one-lane-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "c5c5", json!(["scribe's charge"]));
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["lanes"] = 1.into();
        state["agents"][5]["queue"] = json!(["third's charge"]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        assert_eq!(lanes(&god), 1);
        let in_flight = std::sync::atomic::AtomicUsize::new(0);
        let most = std::sync::atomic::AtomicUsize::new(0);
        pass_with(
            &registry,
            &store,
            &origin.id,
            |world, universe, god, being, message| {
                use std::sync::atomic::Ordering::SeqCst;
                let now = in_flight.fetch_add(1, SeqCst) + 1;
                most.fetch_max(now, SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(100));
                in_flight.fetch_sub(1, SeqCst);
                answered(world, universe, god, being, message)
            },
        );
        assert_eq!(most.into_inner(), 1);
        std::fs::remove_dir_all(&root).ok();
    }

    /// Every `take` the dispatch log recorded, in order: (God, being, the
    /// charge's head as logged — one line, its newlines flattened).
    fn takes(store: &std::path::Path) -> Vec<(String, String, String)> {
        std::fs::read_to_string(crate::universe_dir_in(store).join("dispatch.log"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let rest = line.split_once(" take ")?.1;
                let (who, head) = rest.split_once(": ")?;
                let (god, being) = who.split_once('/')?;
                Some((god.to_string(), being.to_string(), head.to_string()))
            })
            .collect()
    }

    /// A turn that answers. The fixtures' `sim` mind is offline, and an
    /// offline mind's error now leaves its charge queued for a retry, so a
    /// test about order or fairness runs answered turns instead.
    fn answered(_: &Cosmos, _: &Universe, god: &str, being: &str, message: &str) -> Dispatch {
        Dispatch {
            god: god.into(),
            being: being.into(),
            model: "scripted".into(),
            message: message.into(),
            answer: Ok("done".into()),
        }
    }

    /// A God on disk with a queued, idle being; a live mid-turn one (a
    /// `running` label carrying this process's pid); and a stale one (a
    /// `running` label whose pid is gone — the corpse a crash leaves). As a
    /// snapshot reads them — written by hand, because a snapshot is
    /// read-only.
    fn queued_god(store: &std::path::Path, id: &str, name: &str) -> std::path::PathBuf {
        let root = store.join(id);
        std::fs::create_dir_all(&root).unwrap();
        // The God is attuned to `sim`, not to a real model: every dispatch
        // test here goes through the real `pass`/`dispatch`, and a real
        // attunement under ambient keys is a real billed turn (this suite
        // once burned ~1M tokens that way). `sim` is offline by construction
        // — `consult` short-circuits `Kind::Simulated` — and the scripted
        // tests that need an answer carry their own closures.
        std::fs::write(
            root.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":[
                {"id":0,"name":name,"role":"manager","manager":null,"status":"idle","task":"Manage.","queue":[],"model":"sim"},
                {"id":1,"name":"Scribe","role":"worker","manager":0,"status":"idle","task":"Write it down","queue":["the ledger is late"],"model":"sim"},
                {"id":2,"name":"Busy","role":"worker","manager":0,"status":"running","runtime_pid":std::process::id(),"task":"Already working","queue":["more work"],"model":""},
                {"id":3,"name":"Paused","role":"worker","manager":0,"status":"idle","task":"Waiting","queue":["a held charge"],"model":"","paused":true},
                {"id":4,"name":"Stale","role":"worker","manager":0,"status":"running","task":"Crashed mid-turn","queue":["late work"],"model":""},
                {"id":5,"name":"Third","role":"worker","manager":0,"status":"idle","task":"Third","queue":[],"model":""}
            ]}).to_string(),
        )
        .unwrap();
        std::fs::write(root.join("meta.json"), json!({"name":name}).to_string()).unwrap();
        root
    }

    /// A rite left for a busy God is applied by the host between turns; one
    /// only a window can perform waits for it.
    #[test]
    fn rites_waiting_for_a_busy_god_are_applied_between_its_turns() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-rites-{}", crate::stamp()));
        let god_root = queued_god(&root.join("store"), "a1b2", "Ledger");
        let inbox = god_root.join("universe").join("inbox");
        crate::delivery::post(
            &inbox,
            &[
                crate::Rite::Charge {
                    god: "a1b2".into(),
                    being: "5".into(),
                    message: "Brief from the Power.".into(),
                },
                crate::Rite::Unmake { god: "a1b2".into() },
            ],
        )
        .unwrap();
        let (applied, failed) = apply_waiting_rites(&god_root);
        assert_eq!((applied, failed.len()), (1, 0));
        let workspace: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(god_root.join("workspace.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            workspace["agents"][5]["queue"],
            json!(["Brief from the Power."])
        );
        let left = crate::delivery::collect(&inbox);
        assert!(
            matches!(&left[..], [crate::Rite::Unmake { .. }]),
            "{left:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// A being with reports is told to hand the work to them; one without is
    /// told to do it.
    #[test]
    fn a_lead_is_told_to_delegate_and_a_worker_is_not() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-lead-{}", crate::stamp()));
        let store = root.join("store");
        queued_god(&store, "a1b2", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        registry.place("a1b2", &registry.active()).unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let lead = assignment(&cosmos, "a1b2", "0", "Close the month.")
            .unwrap()
            .system();
        assert!(
            lead.contains("YOU LEAD A TEAM: Scribe (idle, 1 queued)"),
            "{lead}"
        );
        assert!(
            lead.contains(r#"kaos pleroma send "Ledger/MEMBER" "BRIEF""#),
            "{lead}"
        );
        assert!(lead.contains(r#"--from "Ledger/Ledger""#), "{lead}");
        let worker = assignment(&cosmos, "a1b2", "1", "Write it down.")
            .unwrap()
            .system();
        assert!(!worker.contains("YOU LEAD A TEAM"), "{worker}");
        assert!(!worker.contains("YOKED WITH"), "{worker}");
        // Yoke the Scribe to the Third: each is told it may speak to the other.
        let path = store.join("a1b2/workspace.json");
        let mut workspace: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        workspace["network"] = json!({"links": [[1, 5]], "messages": []});
        crate::atomic_write(&path, &workspace.to_string()).unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let scribe = assignment(&cosmos, "a1b2", "1", "Write it down.")
            .unwrap()
            .system();
        assert!(scribe.contains("YOKED WITH: Third."), "{scribe}");
        assert!(scribe.contains(r#"--from "Ledger/Scribe""#), "{scribe}");
        let third = assignment(&cosmos, "a1b2", "5", "Help.").unwrap().system();
        assert!(third.contains("YOKED WITH: Scribe."), "{third}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A freshly spawned being outside a plane receives the imaginary-first
    /// doctrine by default, with the five standing cases named — no flag,
    /// no opt-in, no plane active.
    #[test]
    fn fresh_agent_standing_instructions_include_imaginary_first() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-doctrine-{}", crate::stamp()));
        let store = root.join("store");
        queued_god(&store, "a1b2", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        registry.place("a1b2", &registry.active()).unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        // The previous test in this file may have set the plane env var; a
        // fresh being must get the doctrine with none set, so remove it
        // under a guard that restores whatever this process held.
        let held = std::env::var(crate::plane::ENV).ok();
        std::env::remove_var(crate::plane::ENV);
        let text = assignment(&cosmos, "a1b2", "1", "Write it down.")
            .unwrap()
            .system();
        match held {
            Some(value) => std::env::set_var(crate::plane::ENV, value),
            None => std::env::remove_var(crate::plane::ENV),
        }
        assert!(text.contains("IMAGINARY FIRST"), "{text}");
        for name in [
            "NOW OR PARALLEL",
            "TRY BEFORE CAST",
            "RISKY WORK",
            "A-B SHAPES",
            "BACKLOG BYPASS",
        ] {
            assert!(
                text.contains(name),
                "standing instructions must name {name}: {text}"
            );
        }
        assert!(
            text.contains("IMAGINARY: <what the plane showed>"),
            "{text}"
        );
    }

    /// A God with nothing to do when a pass starts still takes a charge that
    /// arrives while another God works: the pass does not make it wait for
    /// every other God's turns to end.
    #[test]
    fn a_god_idle_at_the_start_of_a_pass_takes_work_charged_during_it() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-listen-{}", crate::stamp()));
        let store = root.join("store");
        let busy = queued_god(&store, "a1a1", "Busy God");
        let idle = queued_god(&store, "b2b2", "Idle God");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("a1a1", &origin).unwrap();
        registry.place("b2b2", &origin).unwrap();
        let set_queues = |god: &std::path::Path, first: serde_json::Value| {
            let path = god.join("workspace.json");
            let mut state: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            state["agents"][1]["queue"] = first;
            state["agents"][4]["queue"] = json!([]);
            state["agents"][4]["status"] = "idle".into();
            crate::atomic_write(&path, &state.to_string()).unwrap();
        };
        set_queues(&busy, json!(["long work"]));
        set_queues(&idle, json!([]));
        let runs = pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                if god == "a1a1" {
                    // Long enough for the idle God to have found nothing and
                    // started listening; then a rite charges it.
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    set_queues(&idle, json!(["charged mid-pass"]));
                    crate::host::wake(&store);
                }
                Dispatch {
                    god: god.into(),
                    being: being.into(),
                    model: "scripted".into(),
                    message: message.into(),
                    answer: Ok("done".into()),
                }
            },
        );
        let taken: Vec<_> = runs
            .iter()
            .map(|run| (run.god.as_str(), run.message.as_str()))
            .collect();
        assert!(taken.contains(&("a1a1", "long work")), "{taken:?}");
        assert!(
            taken.contains(&("b2b2", "charged mid-pass")),
            "the idle God took its new charge in the same pass: {taken:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_queued_idle_being_is_taken_and_a_busy_one_is_not() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-take-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        let cosmos = crate::cosmos::Cosmos::read_in(&store, &registry);

        let taken = take(&cosmos);
        assert_eq!(
            taken,
            vec![
                ("d15d".into(), "1".into(), "origin".into()),
                ("d15d".into(), "4".into(), "origin".into())
            ],
            "the queued idle being and the stale corpse are the work; the live mid-turn one is not"
        );

        // A God a window holds open is that window's to drive. The lock is
        // the same advisory file lock the editor takes, so this is exactly
        // what `open` in the snapshot answers from.
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(god_root.join("workspace.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        let locked = crate::cosmos::Cosmos::read_in(&store, &registry);
        assert!(
            take(&locked).is_empty(),
            "an open God's charges are not this host's to take"
        );
        drop(lock);

        // A window waiting to open the God: nothing new is started in it, so
        // the window gets the lock when the running turn ends rather than
        // racing a gap of milliseconds between back-to-back turns.
        crate::workspace::want_open(&god_root);
        assert!(crate::workspace::open_wanted(&god_root));
        assert!(
            take(&crate::cosmos::Cosmos::read_in(&store, &registry)).is_empty(),
            "a wanted God starts no new turn"
        );
        crate::workspace::unwant_open(&god_root);
        assert!(!crate::workspace::open_wanted(&god_root));
        assert_eq!(
            take(&crate::cosmos::Cosmos::read_in(&store, &registry)).len(),
            2,
            "released, the work is taken again"
        );

        // dispatch_enabled off is a person's ask, and it outranks the host.
        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["dispatch_enabled"] = json!(false);
        std::fs::write(&path, state.to_string()).unwrap();
        let held = crate::cosmos::Cosmos::read_in(&store, &registry);
        assert!(take(&held).is_empty(), "the hold is honoured");

        let god: &God = cosmos.gods.first().unwrap();
        let resolved = assignment(&cosmos, &god.id, "1", "the ledger is late").unwrap();
        assert_eq!(resolved.being_name, "Scribe");
        assert_eq!(resolved.task, "Write it down");
        assert_eq!(resolved.model, "sim");
        // An unattuned being inherits its God's mind — the same offline one.
        let inherited = assignment(&cosmos, &god.id, "2", "work").unwrap();
        assert_eq!(inherited.model, "sim");
        std::fs::remove_dir_all(&root).ok();
    }

    /// A `pass` drains a being's queue in order, one dispatch per charge,
    /// and leaves the workspace's queue empty behind it.
    #[test]
    fn a_pass_drains_a_queue_in_order() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-pass-{}", crate::stamp()));
        let store = root.join("store");
        queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();

        // Queue two charges by hand: the workspace is the queue's home.
        let path = store.join("d15d").join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["queue"] = json!([
            "Reply with exactly: KAOS ONE",
            "Reply with exactly: KAOS TWO"
        ]);
        // The stale corpse's queue is not this test's subject; silence it.
        state["agents"][4]["queue"] = json!([]);
        std::fs::write(&path, state.to_string()).unwrap();

        // Up to the per-pass cap, the queue drains: each dispatch takes the
        // head, asks, and leaves the rest for the passes after it.
        // A universe that holds no God gets no dispatch, however full the
        // store's queues are — a scoped host leaves other universes alone.
        assert!(
            pass(&registry, &store, "nowhere").is_empty(),
            "a scope that holds this God nowhere spends nothing"
        );
        let runs = pass_with(&registry, &store, &origin.id, answered);
        // The two charges, then the manager reading both reports in the
        // same pass rather than waiting for the next.
        assert_eq!(runs.len(), 3, "two queued charges, both taken: {runs:?}");
        assert_eq!(runs[0].message, "Reply with exactly: KAOS ONE", "in order");
        assert_eq!(runs[1].message, "Reply with exactly: KAOS TWO");
        assert_eq!(
            runs[2].being, "0",
            "the manager reads its reports: {runs:?}"
        );
        assert_eq!(runs[2].message.matches("REPORT FROM worker 1").count(), 2);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            state["agents"][1]["queue"].as_array().unwrap().is_empty(),
            "the queue is drained"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn pushed_queue_batches_dispatch_together_and_leave_later_arrivals_separate() {
        let root = std::env::temp_dir().join(format!(
            "kaos-queue-push-dispatch-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let store = root.join("store");
        let god = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["queue"] = json!(["first", "second"]);
        state["agents"][4]["queue"] = json!([]);
        std::fs::write(&path, state.to_string()).unwrap();
        crate::workspace::push_queue(&god, &["1".into()], None).unwrap();
        crate::workspace::charge(&god, "1", "later").unwrap();
        let runs = pass_with(&registry, &store, &origin.id, answered);
        // The manager's turn reading the reports follows in the same pass.
        let runs: Vec<_> = runs.into_iter().filter(|run| run.being == "1").collect();
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(runs[0].message, "first\n\nsecond");
        assert_eq!(runs[1].message, "later");
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(state["agents"][1]["queue"], json!([]));
        assert_eq!(state["agents"][1]["queue_batch"], 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn queue_batch_consumption_refuses_changed_prefix_and_held_branches() {
        let root = std::env::temp_dir().join(format!(
            "kaos-queue-push-races-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let god = queued_god(&root, "d15d", "Ledger");
        crate::workspace::charge(&god, "1", "second").unwrap();
        crate::workspace::push_queue(&god, &["1".into()], None).unwrap();
        let batch = queue_head(&god, "1").unwrap();
        assert_eq!(batch.len(), 2);
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][0]["held"] = json!(true);
        std::fs::write(&path, state.to_string()).unwrap();
        assert!(!claim_queue_head(&god, "1", &batch));
        state["agents"][0]["held"] = json!(false);
        state["agents"][1]["queue"][0] = json!("replacement");
        std::fs::write(&path, state.to_string()).unwrap();
        assert!(!claim_queue_head(&god, "1", &batch));
        assert_eq!(queue_head(&god, "1").unwrap()[0], "replacement");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A pass serves every owing being before any being's second turn —
    /// round-robin over the whole owed list, not the last being alone. Two
    /// deep queues trading every turn used to starve a third being's queue
    /// (the live case: a God's gate sat in a third queue while two q≈100
    /// beings alternated forever), so this fixture is exactly that shape.
    #[test]
    fn a_pass_serves_every_owing_being_before_any_second_turn() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-fair-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // The starving shape: two deep queues first, the third being's
        // short queue after them.
        state["agents"][1]["queue"] = json!(["ledger one", "ledger two", "ledger three"]);
        state["agents"][4]["queue"] = json!(["late work", "late work two"]);
        state["agents"][5]["queue"] = json!(["the third's charge"]);
        std::fs::write(&path, state.to_string()).unwrap();
        // Four turns: every owing being's first, then one repeat.
        // Read in the order turns were taken: lanes finish in any order.
        pass_spending(&registry, &store, &origin.id, 4, answered);
        let started: Vec<String> = takes(&store)
            .into_iter()
            .map(|(_, being, _)| being)
            .collect();
        let served: Vec<&str> = started.iter().map(String::as_str).collect();
        assert!(
            served.contains(&"1") && served.contains(&"4") && served.contains(&"5"),
            "all three owing beings were served: {served:?}"
        );
        let first = &served[..served.len().min(3)];
        let distinct = first.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            distinct.len(),
            first.len(),
            "no second turn before every owing being's first: {served:?}"
        );
        let head = std::fs::read_to_string(&path).unwrap();
        let after: serde_json::Value = serde_json::from_str(&head).unwrap();
        assert_eq!(
            after["agents"][1]["queue"],
            json!(["ledger three"]),
            "the deep queue's first two charges ran behind the others' first turns"
        );
        assert_eq!(
            after["agents"][5]["queue"].as_array().unwrap().len(),
            0,
            "the starved being's queue drained"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// The live failure the within-pass rotation missed: long turns meant a
    /// pass often ran only the snapshot's first owed beings, and the served
    /// set was fresh each pass — so the same first beings were re-taken
    /// every pass while later queues (a gate!) never dispatched at all. The
    /// rotation must carry across passes.
    #[test]
    fn a_rotation_carries_across_passes_so_later_queues_are_served() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-rotate-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // The live shape: beings 1 and 2 owe deep queues and sit first in
        // the snapshot; being 5's single charge is the one that must not be
        // starved forever.
        state["agents"][1]["queue"] = json!(["first", "second", "third"]);
        state["agents"][2]["queue"] = json!(["first", "second"]);
        state["agents"][5]["queue"] = json!(["the starved one"]);
        std::fs::write(&path, state.to_string()).unwrap();
        pass_with(&registry, &store, &origin.id, answered);
        let head = std::fs::read_to_string(&path).unwrap();
        let after: serde_json::Value = serde_json::from_str(&head).unwrap();
        assert_eq!(
            after["agents"][5]["queue"].as_array().unwrap().len(),
            0,
            "the later being's charge ran within the same pass once the \
             firsts were served"
        );
        // A second pass must not restart the rotation at beings 1 and 2.
        state = after;
        state["agents"][1]["queue"] = json!(["a fourth"]);
        state["agents"][2]["queue"] = json!(["a third"]);
        state["agents"][5]["queue"] = json!(["the next one"]);
        std::fs::write(&path, state.to_string()).unwrap();
        let runs = pass_with(&registry, &store, &origin.id, answered);
        let served: Vec<&str> = runs.iter().map(|run| run.being.as_str()).collect();
        assert_eq!(
            served.iter().filter(|b| **b == "5").count(),
            1,
            "the later being is served again before the heavy queues get \
             their repeats: {served:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// The live starvation (2026-10-05): once every being had been served
    /// once, the persisted served set held all of them, the "not yet served"
    /// pick found nobody, and every pick fell back to the snapshot's first
    /// owed being — the manager, whose queue never empties because links,
    /// letters and reports keep landing in it. Workers' charges sat queued
    /// for hours. The pick must be least-recently-served, not first.
    #[test]
    fn a_saturated_rotation_still_reaches_a_worker_behind_a_chatty_manager() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-lru-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "e1e1", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("e1e1", &origin).unwrap();
        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][0]["queue"] = json!([
            "note one",
            "note two",
            "note three",
            "note four",
            "note five"
        ]);
        state["agents"][1]["queue"] = json!([]);
        state["agents"][4]["queue"] = json!([]);
        state["agents"][4]["status"] = "idle".into();
        state["agents"][5]["queue"] = json!(["the worker's order"]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        // Every being has been served before: the steady state of a live store.
        let served = crate::universe_dir_in(&store).join("dispatch-served-e1e1.json");
        std::fs::create_dir_all(served.parent().unwrap()).unwrap();
        std::fs::write(&served, r#"["0","1","2","3","4","5"]"#).unwrap();
        let runs = pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| Dispatch {
                god: god.into(),
                being: being.into(),
                model: "scripted".into(),
                message: message.into(),
                answer: Ok("done".into()),
            },
        );
        let taken: Vec<_> = runs
            .iter()
            .map(|run| (run.being.as_str(), run.message.as_str()))
            .collect();
        assert!(
            taken.contains(&("5", "the worker's order")),
            "the worker's queued rite ran despite the manager's endless queue: {taken:?}"
        );
        let worker = taken.iter().position(|(being, _)| *being == "5");
        let second_note = taken.iter().position(|run| *run == ("0", "note two"));
        assert!(
            worker < second_note,
            "the worker went before the manager's second note: {taken:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// A queue head that exactly duplicates the charge behind it decays: the
    /// duplicate is dropped so it never buys a model turn, while a differing
    /// queue is untouched.
    #[test]
    fn an_adjacent_duplicate_charge_decays_before_it_buys_a_turn() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-decay-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["queue"] = json!([
            "sweep the ledger",
            "sweep the ledger",
            "sweep the ledger",
            "then close it"
        ]);
        state["agents"][4]["queue"] = json!([]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let runs = pass_with(&registry, &store, &origin.id, answered);
        let bought = |text: &str| runs.iter().filter(|run| run.message == text).count();
        assert_eq!(
            bought("sweep the ledger"),
            1,
            "three identical charges bought one turn, not three: {runs:?}"
        );
        assert_eq!(
            bought("then close it"),
            1,
            "the differing charge kept its turn"
        );
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            state["agents"][1]["queue"].as_array().unwrap().is_empty(),
            "the pass was elastic: what remained after the decay ran too"
        );
        let log =
            std::fs::read_to_string(crate::universe_dir_in(&store).join("dispatch.log")).unwrap();
        assert!(
            log.contains("decay dropped 2 duplicate charge(s)"),
            "the decay is logged: {log}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// A transient failure — the wire, not the work — puts its charge back
    /// at the queue head, capped at [`MAX_DISPATCH_RETRIES`], so a flaky
    /// network cannot silently eat charged work and a broken mind cannot
    /// buy a failing turn every pass forever.
    #[test]
    fn an_unreachable_mind_is_told_apart_from_failed_work() {
        for error in [
            "OPENAI_API_KEY is not set",
            "ollama HTTP 404: model not found",
        ] {
            assert!(unreachable_mind(error), "{error}");
        }
        // An offline (simulated) mind is a deliberate attunement, not a fault.
        for error in [
            "openrouter: bad json: timed out reading response",
            "tests failed: 3",
            "the mind \"sim\" is offline and nothing was asked",
        ] {
            assert!(!unreachable_mind(error), "{error}");
        }
    }

    /// A provider stall — `bad json: timed out reading response` — is the
    /// wire, not the work: the same turn is answered on an alternate mind
    /// instead of being lost or replayed from the top a pass later.
    #[test]
    fn a_stalled_wire_is_answered_on_an_alternate_mind() {
        let asked = std::cell::RefCell::new(Vec::<String>::new());
        let moves = std::cell::RefCell::new(Vec::<String>::new());
        let answer = answer_with_fallback(
            "openrouter/stalling",
            &["openrouter/alternate".to_string()],
            |model| {
                asked.borrow_mut().push(model.to_string());
                if model == "openrouter/stalling" {
                    Err("openrouter: bad json: timed out reading response".into())
                } else {
                    Ok("answered".into())
                }
            },
            |failed, _, next| moves.borrow_mut().push(format!("{failed} -> {next}")),
        );
        assert_eq!(answer, Ok("answered".to_string()));
        assert_eq!(
            *asked.borrow(),
            ["openrouter/stalling", "openrouter/alternate"]
        );
        assert_eq!(
            *moves.borrow(),
            ["openrouter/stalling -> openrouter/alternate"]
        );
    }

    /// A failure in the work itself is the work's: no other mind is asked.
    #[test]
    fn a_failure_in_the_work_is_not_rerouted() {
        let asked = std::cell::RefCell::new(Vec::<String>::new());
        let answer = answer_with_fallback(
            "openrouter/primary",
            &["openrouter/alternate".to_string()],
            |model| {
                asked.borrow_mut().push(model.to_string());
                Err("turn incomplete: tests failed: 3".into())
            },
            |_, _, _| {},
        );
        assert!(answer.is_err());
        assert_eq!(*asked.borrow(), ["openrouter/primary"]);
    }

    /// Retries back off exponentially — 30s, 60s, 120s — and never past the
    /// ceiling, so a wire that stays down is not hammered every pass.
    #[test]
    fn retries_back_off_exponentially_to_a_ceiling() {
        let secs = |retries| retry_backoff(retries).as_secs();
        assert_eq!([secs(1), secs(2), secs(3), secs(4)], [30, 60, 120, 240]);
        assert_eq!(secs(0), 30, "a first failure still breathes");
        assert_eq!(secs(64), MAX_RETRY_BACKOFF.as_secs());
    }

    /// The alternate mind is told which tool actions the stalled attempt
    /// already ran, so their work is continued, never silently redone.
    #[test]
    fn an_alternate_mind_is_told_what_already_ran() {
        let charge = charge_for_alternate("fix the ledger", "bash cargo test\nok: 12 passed");
        assert!(charge.contains("fix the ledger"), "{charge}");
        assert!(
            charge.contains("bash cargo test") && charge.contains("12 passed"),
            "{charge}"
        );
        assert_eq!(
            charge_for_alternate("fix the ledger", "  "),
            "fix the ledger"
        );
    }

    #[test]
    fn a_transient_failure_requeues_up_to_the_cap_and_a_final_one_rests() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-retry-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["queue"] = json!(["the ledger is late"]);
        state["agents"][4]["queue"] = json!([]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let run = |message: &str, answer: Result<&str, &str>| {
            pass_with(&registry, &store, &origin.id, |_, _, _, _, _| Dispatch {
                god: "Ledger".into(),
                being: "1".into(),
                model: "scripted".into(),
                message: message.into(),
                answer: answer.map(str::to_string).map_err(str::to_string),
            })
        };
        run("the ledger is late", Err("connection reset by peer"));
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(state["agents"][1]["status"], "idle", "resting, not failed");
        assert_eq!(
            state["agents"][1]["queue"],
            json!(["the ledger is late"]),
            "the charge was not eaten"
        );
        assert_eq!(state["agents"][1]["dispatch_retries"], 1);
        // To the cap and one past it.
        for _ in 0..MAX_DISPATCH_RETRIES {
            run("the ledger is late", Err("connection reset by peer"));
        }
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            state["agents"][1]["status"], "failed",
            "past the cap, the charge rests as failed"
        );
        assert!(state["agents"][1]["queue"].as_array().unwrap().is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    /// A crash mid-turn leaves a `running` label with a dead pid; the sweep
    /// reconciles it to `failed` before the pass takes anything, so recovery
    /// is a startup sweep and not archaeology.
    #[test]
    fn a_stale_running_label_is_swept_at_the_pass_gate() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-sweep-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        let path = god_root.join("workspace.json");
        std::fs::create_dir_all(god_root.join("headless")).unwrap();
        let mut prepared: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        prepared["agents"][5]["status"] = "running".into();
        prepared["agents"][5]["runtime_pid"] = serde_json::Value::Null;
        prepared["agents"][5]["last_prompt"] = "recover the stale turn".into();
        prepared["agents"][5]["queue"] = json!([]);
        crate::atomic_write(&path, &prepared.to_string()).unwrap();
        crate::atomic_write(&god_root.join("headless/5.trace"), "").unwrap();
        let log = crate::universe_dir_in(&store).join("dispatch.log");
        sweep_corpses(&store, &registry, "", &log);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            state["agents"][4]["status"], "failed",
            "the corpse (running, no pid) is reconciled"
        );
        assert_eq!(
            state["agents"][2]["status"], "running",
            "the live turn (running, this pid) is untouched"
        );
        assert_eq!(state["agents"][5]["status"], "queued");
        assert_eq!(
            state["agents"][5]["queue"],
            json!(["recover the stale turn"])
        );
        let log_text = std::fs::read_to_string(&log).unwrap();
        assert!(
            log_text.contains("sweep d15d"),
            "the sweep is logged: {log_text}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_failed_no_action_turn_is_requeued_once_but_partial_work_stays_failed() {
        use kaos_core::sessions::{Role, Session, Store};
        let root = std::env::temp_dir().join(format!("kaos-dispatch-recovery-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        std::fs::create_dir_all(god_root.join("headless")).unwrap();

        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["status"] = "failed".into();
        state["agents"][1]["queue"] = json!([]);
        state["agents"][1]["last_prompt"] = "retry the protocol turn".into();
        state["agents"][1]["dispatch_retries"] = 0.into();
        crate::atomic_write(&path, &state.to_string()).unwrap();

        let mut session = Session::new("sim", root.display().to_string());
        session.id = "1".into();
        session.push(Role::User, "retry the protocol turn");
        session.push(
            Role::Model,
            "Turn failed: the mind would not speak in executable blocks",
        );
        Store::new(god_root.join("sessions"))
            .save(&session)
            .unwrap();
        crate::atomic_write(&god_root.join("headless/1.trace"), "").unwrap();
        let log = crate::universe_dir_in(&store).join("dispatch.log");

        sweep_corpses(&store, &registry, "", &log);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(state["agents"][1]["status"], "queued");
        assert_eq!(
            state["agents"][1]["queue"],
            json!(["retry the protocol turn"])
        );
        assert_eq!(state["agents"][1]["dispatch_retries"], 1);

        // A second sweep sees the queued copy and does not add another one.
        sweep_corpses(&store, &registry, "", &log);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(state["agents"][1]["queue"].as_array().unwrap().len(), 1);

        // An observed action makes a failed replay unsafe, even when the
        // retry budget remains.
        let mut state = state;
        state["agents"][1]["status"] = "failed".into();
        state["agents"][1]["queue"] = json!([]);
        state["agents"][1]["dispatch_retries"] = 0.into();
        crate::atomic_write(&path, &state.to_string()).unwrap();
        crate::atomic_write(&god_root.join("headless/1.trace"), "bash: wrote a file").unwrap();
        sweep_corpses(&store, &registry, "", &log);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(state["agents"][1]["status"], "failed");
        assert!(state["agents"][1]["queue"].as_array().unwrap().is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn stale_recovery_puts_the_interrupted_charge_before_later_queue_work() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-order-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        std::fs::create_dir_all(god_root.join("headless")).unwrap();

        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][5]["status"] = "running".into();
        state["agents"][5]["runtime_pid"] = serde_json::Value::Null;
        state["agents"][5]["last_prompt"] = "interrupted charge".into();
        state["agents"][5]["queue"] = json!(["later charge"]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        crate::atomic_write(&god_root.join("headless/5.trace"), "").unwrap();
        let log = crate::universe_dir_in(&store).join("dispatch.log");

        sweep_corpses(&store, &registry, "", &log);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(state["agents"][5]["status"], "queued");
        assert_eq!(
            state["agents"][5]["queue"],
            json!(["interrupted charge", "later charge"])
        );
        assert_eq!(state["agents"][5]["dispatch_retries"], 1);

        // Reconciliation is idempotent even when the requeued charge has not
        // been dispatched yet.
        sweep_corpses(&store, &registry, "", &log);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            state["agents"][5]["queue"],
            json!(["interrupted charge", "later charge"])
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn stale_success_without_tools_is_not_replayed() {
        use kaos_core::sessions::{Role, Session, Store};
        let root = std::env::temp_dir().join(format!("kaos-dispatch-success-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        std::fs::create_dir_all(god_root.join("headless")).unwrap();

        let path = god_root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["status"] = "running".into();
        state["agents"][1]["runtime_pid"] = serde_json::Value::Null;
        state["agents"][1]["last_prompt"] = "already completed".into();
        state["agents"][1]["queue"] = json!([]);
        crate::atomic_write(&path, &state.to_string()).unwrap();

        let mut session = Session::new("sim", root.display().to_string());
        session.id = "1".into();
        session.push(Role::User, "already completed");
        session.push(Role::Model, "Completed without using tools.");
        Store::new(god_root.join("sessions"))
            .save(&session)
            .unwrap();
        crate::atomic_write(&god_root.join("headless/1.trace"), "").unwrap();
        let log = crate::universe_dir_in(&store).join("dispatch.log");

        sweep_corpses(&store, &registry, "", &log);
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(state["agents"][1]["status"], "failed");
        assert!(state["agents"][1]["queue"].as_array().unwrap().is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_note_is_one_line_even_when_the_text_carries_newlines() {
        // Live defect (Sep 23): multi-piece format! inside append_line made
        // several write syscalls, so concurrent god passes interleaved and
        // two log entries fused onto one line. note() must flatten.
        let root = std::env::temp_dir().join(format!("kaos-note-flat-{}", crate::stamp()));
        let log = root.join("dispatch.log");
        note(
            &log,
            "failed g/2: turn incomplete: **Turn result**\n\nsecond paragraph\n\twith a tab",
        );
        note(&log, "pass ends: 4 turn(s) run");
        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "each note is exactly one line: {text:?}");
        assert!(lines[0].contains("Turn result**"));
        assert!(lines[0].contains("second paragraph"));
        assert!(lines[0].contains("with a tab"));
        assert!(!lines[0].contains('\n'));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_dispatch_records_asked_and_answered_and_a_failure_stays_a_failure() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-run-{}", crate::stamp()));
        let store = root.join("store");
        queued_god(&store, "d15d", "Ledger");
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        registry.place("d15d", &origin).unwrap();
        let cosmos = crate::cosmos::Cosmos::read_in(&store, &registry);

        // A being that does not exist is recorded once and dropped.
        let ghost = dispatch(&cosmos, &origin, "d15d", "99", "hello");
        assert!(ghost.answer.is_err());

        // The real being, against the real mind it is attuned to. This test
        // costs one model call when a key is configured, and is skipped
        // rather than failed when there is none — an offline machine cannot
        // fail for lacking one.
        let charged = dispatch(
            &cosmos,
            &origin,
            "d15d",
            "1",
            "Reply with exactly: KAOS DISPATCH LINK UP",
        );
        match &charged.answer {
            Ok(answer) => assert!(!answer.trim().is_empty(), "an answer is not silence"),
            Err(error) => assert!(
                error.contains("offline")
                    || error.contains("OPENROUTER_API_KEY")
                    || error.contains("unavailable"),
                "an unexpected failure: {error}"
            ),
        }

        let facts = crate::chronicle::Chronicle::open(&origin).recent(10);
        let verbs: Vec<&str> = facts.iter().map(|fact| fact.verb.as_str()).collect();
        assert!(
            verbs.contains(&"dispatched"),
            "the ask is in the chronicle: {verbs:?}"
        );
        if charged.ok() {
            assert!(
                verbs.contains(&"answered"),
                "the answer is in the chronicle: {verbs:?}"
            );
        } else {
            assert!(verbs.contains(&"failed"), "so is a failure: {verbs:?}");
        }
        assert!(facts
            .iter()
            .all(|fact| fact.god == "Ledger" || fact.object == "Ledger"));
        std::fs::remove_dir_all(&root).ok();
    }

    /// Set one fixture God's workspace up for a dispatch test: being 1 owes
    /// `queue`, and the stale corpse (being 4) is quieted.
    fn owing_god(
        store: &std::path::Path,
        registry: &Registry,
        id: &str,
        queue: serde_json::Value,
    ) -> std::path::PathBuf {
        let root = queued_god(store, id, &format!("God {id}"));
        registry.place(id, &registry.active()).unwrap();
        let path = root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["queue"] = queue;
        state["agents"][4]["queue"] = json!([]);
        state["agents"][4]["status"] = "idle".into();
        crate::atomic_write(&path, &state.to_string()).unwrap();
        root
    }

    fn agent(root: &std::path::Path, id: usize) -> serde_json::Value {
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("workspace.json")).unwrap())
                .unwrap();
        state["agents"][id].clone()
    }

    /// Six Gods owing forty charges each: one pass spends the whole default
    /// budget of sixteen turns, and every God is offered its first turn
    /// before any God takes a second. The pass used to be four serial turns
    /// per God, so a God holding 123 charges owed the last one for days.
    #[test]
    fn a_pass_takes_sixteen_turns_round_robin_across_six_gods() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-rr-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let ids = ["c0c0", "c1c1", "c2c2", "c3c3", "c4c4", "c5c5"];
        for id in ids {
            let charges: Vec<String> = (0..40).map(|n| format!("{id} charge {n}")).collect();
            owing_god(&store, &registry, id, json!(charges));
        }
        let order = std::sync::Mutex::new(Vec::<String>::new());
        let charges = std::sync::Mutex::new(Vec::<String>::new());
        let runs = pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                order.lock().unwrap().push(god.to_string());
                if being == "1" {
                    charges.lock().unwrap().push(god.to_string());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                Dispatch {
                    god: god.into(),
                    being: being.into(),
                    model: "scripted".into(),
                    message: message.into(),
                    answer: Ok("done".into()),
                }
            },
        );
        let order = order.into_inner().unwrap();
        assert_eq!(
            runs.len(),
            16,
            "one pass spends the default budget: {order:?}"
        );
        let firsts: std::collections::BTreeSet<&String> = order[..6].iter().collect();
        assert_eq!(
            firsts.len(),
            6,
            "every God's first turn before any repeat: {order:?}"
        );
        // Turns are claimed in fair rounds, but recorded when they start, and
        // a claim's file work can let a later claim start first; so fairness
        // is read from the counts: 16 turns over six Gods is two or three each.
        for id in ids {
            let taken = order.iter().filter(|god| *god == id).count();
            assert!((2..=3).contains(&taken), "rounds stay fair: {order:?}");
        }
        // A manager reading its worker's report is a turn, not a charge.
        let charges = charges.into_inner().unwrap();
        for id in ids {
            let taken = charges.iter().filter(|god| *god == id).count();
            assert_eq!(
                agent(&store.join(id), 1)["queue"].as_array().unwrap().len(),
                40 - taken,
                "{id}: only answered charges left the queue"
            );
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// A take that never landed — the turn errored before it ran — is not a
    /// served being: its charge is still queued and it is taken FIRST next
    /// pass, ahead of the chatty manager the ledger says was served longer
    /// ago. The ledger used to record a take as served whether or not the
    /// turn ran, and the charge left the queue before the model was asked.
    #[test]
    fn a_take_that_never_landed_is_taken_first_next_pass() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-starve-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "f0f0", json!([]));
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let notes: Vec<String> = (0..40).map(|n| format!("note {n}")).collect();
        state["agents"][0]["queue"] = json!(notes);
        state["agents"][5]["queue"] = json!(["the worker's order"]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let ledger = crate::universe_dir_in(&store).join("dispatch-served-f0f0.json");
        std::fs::write(&ledger, r#"["0","5"]"#).unwrap();
        // Pass one: the worker's turn never lands.
        pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| Dispatch {
                god: god.into(),
                being: being.into(),
                model: "scripted".into(),
                message: message.into(),
                answer: if being == "5" {
                    Err("the being could not be resolved".into())
                } else {
                    Ok("noted".into())
                },
            },
        );
        let served: Vec<String> =
            serde_json::from_str(&std::fs::read_to_string(&ledger).unwrap()).unwrap();
        assert_eq!(served.last().map(String::as_str), Some("0"), "{served:?}");
        assert_eq!(agent(&god, 5)["queue"], json!(["the worker's order"]));
        // Pass two: the worker's charge is the first thing taken.
        let order = std::sync::Mutex::new(Vec::<(String, String)>::new());
        pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                order
                    .lock()
                    .unwrap()
                    .push((being.to_string(), message.to_string()));
                Dispatch {
                    god: god.into(),
                    being: being.into(),
                    model: "scripted".into(),
                    message: message.into(),
                    answer: Ok("done".into()),
                }
            },
        );
        let order = order.into_inner().unwrap();
        assert_eq!(
            order.first(),
            Some(&("5".to_string(), "the worker's order".to_string())),
            "{order:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// An errored turn leaves its charge at the head with one retry counted,
    /// and the SAME charge runs again next pass; the third failure parks it
    /// with a reason a person can read, and the being's later work goes on.
    #[test]
    fn an_errored_turn_keeps_its_charge_and_a_third_failure_parks_it() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-park-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(
            &store,
            &registry,
            "e0e0",
            json!(["the owed audit", "later work"]),
        );
        let asked = std::sync::Mutex::new(Vec::<String>::new());
        let fail = |error: &'static str| {
            pass_with(
                &registry,
                &store,
                &origin.id,
                |_, _, god, being, message| {
                    // The manager reading the park report is not this test's.
                    if being == "1" {
                        asked.lock().unwrap().push(message.to_string());
                    }
                    Dispatch {
                        god: god.into(),
                        being: being.into(),
                        model: "scripted".into(),
                        message: message.into(),
                        answer: Err(error.into()),
                    }
                },
            )
        };
        fail("openrouter: timed out reading response");
        let worker = agent(&god, 1);
        assert_eq!(worker["queue"], json!(["the owed audit", "later work"]));
        assert_eq!(worker["dispatch_retries"], 1);
        assert_eq!(worker["status"], "idle");
        fail("provider returned HTTP 500");
        assert_eq!(agent(&god, 1)["dispatch_retries"], 2);
        assert_eq!(
            agent(&god, 1)["queue"],
            json!(["the owed audit", "later work"])
        );
        fail("openrouter: timed out reading response");
        assert_eq!(
            asked.lock().unwrap().clone(),
            vec!["the owed audit"; 3],
            "the same charge was retried, never re-derived"
        );
        let worker = agent(&god, 1);
        assert_eq!(
            worker["queue"],
            json!(["later work"]),
            "parked, not dropped"
        );
        assert_eq!(worker["status"], "failed");
        assert_eq!(worker["parked"][0]["charge"], "the owed audit");
        let reason = worker["parked_reason"].as_str().unwrap();
        assert!(
            reason.contains("failed 3 times") && reason.contains("timed out"),
            "{reason}"
        );
        let log =
            std::fs::read_to_string(crate::universe_dir_in(&store).join("dispatch.log")).unwrap();
        assert!(log.contains("park e0e0/1: failed 3 times"), "{log}");
        // The sweep does not resurrect a parked charge, and the next one runs.
        let runs = pass_with(&registry, &store, &origin.id, answered);
        let taken: Vec<&str> = runs.iter().map(|run| run.message.as_str()).collect();
        assert!(taken.contains(&"later work"), "{taken:?}");
        assert!(!taken.contains(&"the owed audit"), "{taken:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// A God's own `turn_budget_s` bounds a dispatched turn; with no pin the
    /// soft clock is the turn's rung on the ladder less its grace. A flat
    /// four minutes cut 126 of 179 overnight answers (2026-10-09) short
    /// before they handed anything out: "the wall clock closed before the
    /// send batch", night after night.
    #[test]
    fn a_dispatched_turn_is_bounded_by_the_gods_pin_or_its_rung_on_the_ladder() {
        use crate::turn_ladder::{TurnKind, GRACE};
        let root = std::env::temp_dir().join(format!("kaos-dispatch-budget-{}", crate::stamp()));
        let god = queued_god(&root, "b0b0", "Bounded");
        let unpinned = ["KAOS_AGENT_TURN_BUDGET_S", "KAOS_HOST_TURN_BUDGET_S"]
            .iter()
            .all(|key| kaos_core::config::positive_number(key).is_none());
        if unpinned {
            assert_eq!(host_turn_budget(&god), None);
            for kind in [TurnKind::Routine, TurnKind::Build] {
                if kaos_core::config::positive_number(&kind.setting()).is_none() {
                    assert_eq!(soft_clock(&god, kind), kind.default_ceiling() - GRACE);
                }
            }
        }
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["turn_budget_s"] = json!(1);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        assert_eq!(
            host_turn_budget(&god),
            Some(std::time::Duration::from_secs(1))
        );
        assert_eq!(
            soft_clock(&god, TurnKind::Build),
            std::time::Duration::from_secs(1)
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// A one-second turn is asked to finish, stops, and the pass goes on to
    /// the next God's work rather than waiting on a runaway.
    #[test]
    fn a_one_second_turn_is_wound_up_and_the_pass_moves_on() {
        use kaos_agent::conductor::{Chat, Conductor};
        struct Dawdler(std::sync::atomic::AtomicBool);
        impl Chat for Dawdler {
            fn respond(&self, _system: &str, transcript: &str) -> Result<String, String> {
                if transcript.contains("LAST turn") {
                    self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                    return Ok(
                        "<act tool=\"finish\"><message>dug for a second</message></act>".into(),
                    );
                }
                std::thread::sleep(std::time::Duration::from_millis(400));
                Ok("<act tool=\"bash\"><cmd>echo still going</cmd></act>".into())
            }
            fn label(&self) -> String {
                "dawdler".into()
            }
        }
        let root = std::env::temp_dir().join(format!("kaos-dispatch-wind-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let slow = owing_god(
            &store,
            &registry,
            "a0a0",
            json!(["dig forever", "then this"]),
        );
        owing_god(&store, &registry, "a1a1", json!(["quick work"]));
        let path = slow.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["turn_budget_s"] = json!(1);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let told = std::sync::atomic::AtomicBool::new(false);
        let began = std::time::Instant::now();
        let runs = pass_with(
            &registry,
            &store,
            &origin.id,
            |world, _, god, being, message| {
                let answer = if message == "dig forever" {
                    let assignment = assignment(world, god, being, message).unwrap();
                    let mut conductor = Conductor::new(&root);
                    conductor.max_steps = 500;
                    conductor.turn_budget = Some(soft_clock(&assignment.root, assignment.kind));
                    let mind = Dawdler(std::sync::atomic::AtomicBool::new(false));
                    let session = conductor.run(message, &mind, |_| {});
                    if mind.0.load(std::sync::atomic::Ordering::SeqCst) {
                        told.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    match session.error {
                        Some(error) => Err(error),
                        None if session.finished => Ok(session.final_message),
                        None => Ok(format!("stopped at its budget: {}", session.final_message)),
                    }
                } else {
                    Ok("done".into())
                };
                Dispatch {
                    god: god.into(),
                    being: being.into(),
                    model: "scripted".into(),
                    message: message.into(),
                    answer,
                }
            },
        );
        assert!(
            told.load(std::sync::atomic::Ordering::SeqCst),
            "the finish-now note reached the mind"
        );
        assert!(
            runs.iter()
                .any(|run| run.answer.as_deref() == Ok("dug for a second")),
            "the wound-up turn answered: {runs:?}"
        );
        assert!(
            began.elapsed() < std::time::Duration::from_secs(8),
            "{:?}",
            began.elapsed()
        );
        let taken: Vec<&str> = runs.iter().map(|run| run.message.as_str()).collect();
        assert!(
            taken.contains(&"quick work"),
            "the next God was served: {taken:?}"
        );
        assert!(
            taken.contains(&"then this"),
            "the bounded God went on to its next charge: {taken:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// An idle round is not an event: repeated empty passes leave the
    /// dispatch log silent instead of drowning diagnosis in heartbeat lines.
    #[test]
    fn abraxas_sequence_rite_controls_live_dispatch_mode() {
        let root = std::env::temp_dir().join(format!("kaos-seq-rite-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        assert!(dispatch_sequential_in(&store), "default sequential");
        set_dispatch_sequential(&store, false).unwrap();
        assert!(!dispatch_sequential_in(&store));
        assert_eq!(effective_max_in_flight_in(&store), max_in_flight());
        set_dispatch_sequential(&store, true).unwrap();
        assert!(dispatch_sequential_in(&store));
        assert_eq!(effective_max_in_flight_in(&store), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn idle_passes_do_not_fill_the_dispatch_log() {
        let root = std::env::temp_dir().join(format!("kaos-idle-pass-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        for _ in 0..20 {
            assert!(pass(&registry, &store, "").is_empty());
        }
        let log = std::fs::read_to_string(crate::universe_dir_in(&store).join("dispatch.log"))
            .unwrap_or_default();
        assert!(log.is_empty(), "idle passes wrote: {log}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// `health` reads the queues and the log: depth, takes in the latest
    /// round, and timeouts in the last hour, per God.
    /// The budgeter plugin gates charges before the model call, using the
    /// balance file and thresholds read from its own manifest.
    #[test]
    fn a_budget_plugin_denies_at_the_floor_and_allows_above_the_ceiling() {
        let root = std::env::temp_dir().join(format!("kaos-budget-gate-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let plugin = crate::universe_dir_in(&store)
            .join("plugins")
            .join("credit-budget");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(
            plugin.join("manifest.rebis"),
            r#"(plugin "credit-budget"
  (hook gate-charge (charge remaining)
    (if (< remaining 200) "deny"
        (if (< remaining 1500) "plan" "allow"))))"#,
        )
        .unwrap();
        let credits = crate::universe_dir_in(&store).join("credits.json");
        std::fs::write(&credits, r#"{"remaining_cents": 100}"#).unwrap();
        owing_god(&store, &registry, "b0b0", json!(["REPORT FROM worker\nroutine work"]));
        let ran = std::sync::atomic::AtomicUsize::new(0);
        let runs = pass_spending(&registry, &store, &origin.id, 1, |_, _, god, being, message| {
            ran.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            scripted(god, being, message)
        });
        assert!(runs.is_empty(), "the denied charge did not run: {runs:?}");
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 0);
        let log = std::fs::read_to_string(crate::universe_dir_in(&store).join("dispatch.log"))
            .unwrap_or_default();
        assert!(log.contains("budget deny b0b0/1"), "{log}");

        // Between floor and ceiling only a direct/person charge is allowed.
        std::fs::write(&credits, r#"{"remaining_cents": 500}"#).unwrap();
        let routines = pass_spending(&registry, &store, &origin.id, 1, |_, _, god, being, message| {
            scripted(god, being, message)
        });
        assert!(routines.is_empty(), "routine work waits in plan-only band: {routines:?}");
        let path = god_root_of(&store, "b0b0").join("workspace.json");
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut state = state;
        state["agents"][1]["queue"] = json!(["MESSAGE from the person.\nRun the check now."]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let direct = pass_spending(&registry, &store, &origin.id, 1, |_, _, god, being, message| {
            scripted(god, being, message)
        });
        assert_eq!(direct.len(), 1, "a person charge passes plan-only: {direct:?}");

        // Above the ceiling routine work runs again.
        std::fs::write(&credits, r#"{"remaining_cents": 5000}"#).unwrap();
        crate::workspace::push_queue(&god_root_of(&store, "b0b0"), &["2".into()], None).ok();
        let state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut state = state;
        state["agents"][1]["queue"] = json!(["REPORT FROM worker\nroutine work"]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let above = pass_spending(&registry, &store, &origin.id, 1, |_, _, god, being, message| {
            scripted(god, being, message)
        });
        assert_eq!(above.len(), 1, "above the ceiling routine work runs: {above:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn broken_gate_or_configured_balance_cannot_bypass_the_budget() {
        let root = std::env::temp_dir().join(format!("kaos-gate-error-{}", crate::stamp()));
        let store = root.join("store");
        let catalog = crate::universe_dir_in(&store);
        let plugin = catalog.join("plugins").join("credit-budget");
        std::fs::create_dir_all(&plugin).unwrap();
        let registry = Registry::open_in(&catalog).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "baad", json!(["queued work"]));
        let manifest = plugin.join("manifest.rebis");
        let credits = catalog.join("credits.json");
        let denied = || {
            let runs = pass_spending(&registry, &store, &origin.id, 1, |_, _, _, _, _| {
                panic!("malformed budget data allowed a model call")
            });
            assert!(runs.is_empty());
            assert_eq!(agent(&god, 1)["queue"], json!(["queued work"]));
        };
        std::fs::write(&manifest, r#"(plugin "bad" (hook gate-charge (x) x))"#).unwrap();
        std::fs::write(&credits, r#"{"remaining_cents": 0}"#).unwrap();
        denied();
        std::fs::write(
            &manifest,
            r#"(plugin "budget" (hook gate-charge (x y) "allow"))"#,
        )
        .unwrap();
        std::fs::write(&credits, r#"{"remaining_cents": -1}"#).unwrap();
        denied();
        std::fs::write(&credits, "{").unwrap();
        denied();
        std::fs::remove_file(&credits).unwrap();
        // Dispatch policies still apply without any balance data.
        std::fs::write(&manifest, r#"(plugin "pause" (hook gate-dispatch (msg) 'deny))"#).unwrap();
        denied();
        std::fs::write(
            &manifest,
            r#"(plugin "budget" (hook gate-charge (x y) "allow"))"#,
        )
        .unwrap();
        let runs = pass_spending(
            &registry,
            &store,
            &origin.id,
            1,
            |_, _, god, being, message| scripted(god, being, message),
        );
        assert_eq!(runs.len(), 1, "absent balances remain optional");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn pause_during_a_pass_preserves_the_next_charge() {
        let root = std::env::temp_dir().join(format!("kaos-live-pause-{}", crate::stamp()));
        let store = root.join("store");
        let catalog = crate::universe_dir_in(&store);
        std::fs::create_dir_all(&catalog).unwrap();
        let registry = Registry::open_in(&catalog).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "face", json!(["first", "next"]));
        let runs = pass_tuned(
            &registry,
            &store,
            &origin.id,
            Tuning {
                budget: 3,
                max_in_flight: 1,
                slow_after: slow_after(),
            },
            |_, _, god, being, message| {
                let mut book = crate::multiverse::Catalog::open_in(&catalog).unwrap();
                let mv = book.open_one();
                book.pause(&mv).unwrap();
                scripted(god, being, message)
            },
        );
        assert_eq!(runs.len(), 1);
        assert_eq!(agent(&god, 1)["queue"], json!(["next"]));
        std::fs::remove_dir_all(root).ok();
    }

    /// I2: a paused multiverse runs nothing, logs nothing and schedules
    /// nothing, even when a caller invokes the dispatch pass directly.
    #[test]
    fn a_paused_multiverse_pass_writes_nothing_and_starts_no_charge() {
        let root = std::env::temp_dir().join(format!("kaos-paused-pass-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "b1b1", json!(["queued work"]));
        let mut catalog = crate::multiverse::Catalog::open_in(&crate::universe_dir_in(&store)).unwrap();
        let mv = catalog.open_one();
        catalog.pause(&mv).unwrap();
        let ran = std::sync::atomic::AtomicUsize::new(0);
        let runs = pass_spending(&registry, &store, &origin.id, 1, |_, _, god, being, message| {
            ran.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            scripted(god, being, message)
        });
        assert!(runs.is_empty(), "paused pass took work: {runs:?}");
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 0);
        let log = crate::universe_dir_in(&store).join("dispatch.log");
        assert!(
            !log.exists() || std::fs::read_to_string(&log).unwrap().is_empty(),
            "paused pass wrote to dispatch.log"
        );
        assert_eq!(agent(&god, 1)["queue"], json!(["queued work"]));
        catalog.resume(&mv).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn person_messages_outrank_abraxas_and_preempt_normal_round_limits() {
        assert_eq!(urgency("MESSAGE from the person.\nNow."), 0);
        assert_eq!(urgency("MESSAGE from Abraxas. Answer this."), 1);
        assert_eq!(urgency("REPORT FROM someone"), 2);
        let owing: std::collections::BTreeSet<String> = ["g".to_string()].into_iter().collect();
        let empty = std::collections::BTreeSet::new();
        // With a turn left in the round, an urgent claim starts immediately
        // even when the normal in-flight cap is already full.
        let rounds = Rounds::bounded(2, 2, owing.clone(), empty.clone());
        assert!(matches!(rounds.try_claim("normal", false), Claim::Granted));
        // Parallel mode lets an urgent charge take one extra lane.
        assert!(matches!(rounds.try_claim("g", true), Claim::Granted));
        // A spent round with nothing in flight still ends for the next pass.
        let spent = Rounds::bounded(0, 1, owing, empty);
        assert!(matches!(spent.try_claim("g", true), Claim::Spent | Claim::Wait));
    }

    #[test]
    fn urgent_claims_share_one_extra_lane_and_wait_without_spending() {
        let rounds = Rounds::bounded(4, 2, Default::default(), Default::default());
        for god in ["a", "b"] {
            assert!(matches!(rounds.try_claim(god, false), Claim::Granted));
            rounds.started(god);
        }
        assert!(matches!(rounds.try_claim("c", true), Claim::Granted));
        rounds.started("c");
        assert!(matches!(rounds.try_claim("d", true), Claim::Wait));
        assert_eq!(rounds.lock().running, 3);
        assert_eq!(rounds.lock().budget, 1);
        rounds.finished(false);
        assert!(matches!(rounds.try_claim("d", true), Claim::Granted));
        assert_eq!(rounds.lock().running, 3);
    }

    #[test]
    fn bounded_worker_inherits_inference_priority_across_the_thread_boundary() {
        use kaos_agent::inference::{priority_now, with_priority, Priority};
        for (message, rank, expected) in [
            ("MESSAGE from the person.", 0, Priority::Interactive),
            ("priority: high", 0, Priority::High),
            ("MESSAGE from Abraxas", 1, Priority::High),
            ("run checks", 1, Priority::Normal),
            ("report", 3, Priority::Background),
        ] {
            let seen = with_priority(inference_priority(message, rank), || {
                unless_cancelled(None, EVICTION_GRACE, priority_now)
            });
            assert_eq!(seen, Some(expected));
        }
    }

    #[test]
    fn sequential_mode_queues_urgent_work_next_without_overlapping_the_active_turn() {
        let empty = std::collections::BTreeSet::new();
        let rounds = Rounds::bounded(4, 1, empty.clone(), empty);
        // One routine turn is active and holds the only lane.
        assert!(matches!(rounds.try_claim("routine", false), Claim::Granted));
        rounds.started("routine");
        // Person / Abraxas work arrives: it waits for the active turn, but
        // marks itself urgent so nothing else can sneak ahead.
        assert!(matches!(rounds.try_claim("person", true), Claim::Wait));
        assert!(matches!(rounds.try_claim("other", false), Claim::Wait));
        rounds.finished(false);
        // The urgent work takes the very next slot, still only one lane.
        assert!(matches!(rounds.try_claim("person", true), Claim::Granted));
        assert_eq!(rounds.lock().running, 1);
        rounds.started("person");
        assert!(matches!(rounds.try_claim("other", false), Claim::Wait));
    }

    #[test]
    fn sequential_dispatch_switch_bounds_the_round_to_one_lane() {
        let _serial = kaos_core::config::test_env_lock().lock().unwrap_or_else(|p| p.into_inner());
        let previous = std::env::var("KAOS_DISPATCH_SEQUENTIAL").ok();
        std::env::remove_var("KAOS_DISPATCH_SEQUENTIAL");
        assert!(dispatch_sequential(), "sequential is the default");
        assert_eq!(effective_max_in_flight(), 1);
        std::env::set_var("KAOS_DISPATCH_SEQUENTIAL", "0");
        assert!(!dispatch_sequential());
        assert_eq!(effective_max_in_flight(), max_in_flight());
        std::env::set_var("KAOS_DISPATCH_SEQUENTIAL", "1");
        assert!(dispatch_sequential());
        assert_eq!(effective_max_in_flight(), 1);
        match previous {
            Some(value) => std::env::set_var("KAOS_DISPATCH_SEQUENTIAL", value),
            None => std::env::remove_var("KAOS_DISPATCH_SEQUENTIAL"),
        }
    }

    #[test]
    fn health_reports_queue_depth_takes_and_recent_timeouts() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-health-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        owing_god(&store, &registry, "d0d0", json!(["one", "two", "three"]));
        let now = crate::stamp();
        let old = now - 2 * 3_600_000;
        std::fs::write(
            crate::universe_dir_in(&store).join("dispatch.log"),
            format!(
                "{old} failed d0d0/1: openrouter: timed out reading response\n\
                 {old} pass begins (within \"origin\")\n\
                 {now} pass begins (within \"origin\")\n\
                 {now} take d0d0/1: one\n\
                 {now} failed d0d0/1: openrouter: timed out reading response\n\
                 {now} take d0d0/1: one\n"
            ),
        )
        .unwrap();
        let report = health(&registry, &store);
        let row = report
            .lines()
            .find(|line| line.starts_with("God d0d0"))
            .unwrap_or_else(|| panic!("{report}"));
        let cells: Vec<&str> = row.split_whitespace().rev().take(5).collect();
        // TIMEOUTS(1H), TAKES(PASS), PARKED, RUNNING, QUEUED — read backwards.
        // Five queued: three for being 1, one each behind the live and paused beings.
        assert_eq!(cells, vec!["1", "2", "0", "1", "5"], "{report}");
        assert!(report.contains("s ago"), "{report}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// A `priority: high` item is taken first in the pass, ahead of every
    /// normal item — even from the back of its queue — and inside a God the
    /// being answering the person or Abraxas goes before the rest.
    #[test]
    fn priority_high_goes_first_and_an_escalation_answer_leads_its_god() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-priority-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        owing_god(
            &store,
            &registry,
            "a0a0",
            json!(["routine one", "routine two"]),
        );
        let urgent = owing_god(
            &store,
            &registry,
            "b0b0",
            json!([
                "routine three",
                "MESSAGE from the person.\npriority: high\nfinish the owed audit"
            ]),
        );
        let path = urgent.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][0]["queue"] = json!(["a manager's note"]);
        state["agents"][5]["queue"] = json!(["MESSAGE from Abraxas. Answer: yes, ship it."]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        pass_spending(&registry, &store, &origin.id, 4, answered);
        // The order turns were taken, which lanes may finish in any order.
        let order: Vec<String> = takes(&store).into_iter().map(|(_, _, head)| head).collect();
        assert!(order[0].ends_with("finish the owed audit"), "{order:?}");
        let b0b0: Vec<&String> = order
            .iter()
            .filter(|message| {
                !message.starts_with("routine one") && !message.starts_with("routine two")
            })
            .collect();
        assert!(
            b0b0.get(1)
                .is_some_and(|message| message.starts_with("MESSAGE from Abraxas")),
            "the escalation answer leads its God after the high item: {order:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    fn letter(n: usize) -> String {
        crate::mail::envelope("Peer/Peer", &format!("letter {n}"))
    }

    fn scripted(god: &str, being: &str, message: &str) -> Dispatch {
        Dispatch {
            god: god.into(),
            being: being.into(),
            model: "scripted".into(),
            message: message.into(),
            answer: Ok("done".into()),
        }
    }

    /// A `running` label this very host wrote for a turn it no longer has
    /// in flight — the turn's thread died, or its settle failed — read as
    /// live, because its pid is the host's own and the host is alive: the
    /// snapshot's take and the claim both refused the being until the host
    /// restarted (observed: Budget Office wedged three hours on one). Only a
    /// turn this process really has in flight holds its being.
    #[test]
    fn a_claim_this_host_left_without_a_turn_in_flight_does_not_wedge_the_queue() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-orphan-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "d0d0", json!(["the owed audit"]));
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["status"] = "running".into();
        state["agents"][1]["runtime_pid"] = std::process::id().into();
        state["agents"][1]["dispatch_claim"] = 1.into();
        crate::atomic_write(&path, &state.to_string()).unwrap();
        std::fs::create_dir_all(god.join("headless")).unwrap();
        std::fs::write(god.join("headless").join("1.trace"), "").unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        assert!(
            take(&cosmos).iter().any(|(_, being, _)| being == "1"),
            "an orphaned claim is not a turn in flight"
        );
        let asked = std::sync::Mutex::new(Vec::<String>::new());
        pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                asked.lock().unwrap().push(format!("{being}: {message}"));
                scripted(god, being, message)
            },
        );
        assert!(
            asked
                .lock()
                .unwrap()
                .contains(&"1: the owed audit".to_string()),
            "{:?}",
            asked.lock().unwrap()
        );
        assert_eq!(agent(&god, 1)["queue"], json!([]));
        // A label this host holds for a turn it IS running still blocks.
        assert!(blocking_status(&god, &agent(&god, 2)));
        std::fs::remove_dir_all(&root).ok();
    }

    /// A manager a day behind on letters and reports took them one model
    /// turn each (155 queued, one a pass). A deep queue now hands the turn
    /// the run of letters at its head together, bounded, so a backlog drains
    /// several items a turn instead of one.
    #[test]
    fn a_deep_queue_of_letters_drains_several_in_one_turn() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-drain-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let letters: Vec<String> = (0..40).map(letter).collect();
        let god = owing_god(&store, &registry, "d1d1", json!(letters));
        let asked = std::sync::Mutex::new(Vec::<String>::new());
        pass_spending(
            &registry,
            &store,
            &origin.id,
            1,
            |_, _, god, being, message| {
                asked.lock().unwrap().push(message.to_string());
                scripted(god, being, message)
            },
        );
        let asked = asked.into_inner().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0], letters[..DEFAULT_DRAIN_BATCH].join("\n\n"));
        assert_eq!(
            agent(&god, 1)["queue"],
            json!(letters[DEFAULT_DRAIN_BATCH..]),
            "the whole batch left the queue, nothing else did"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// Real work does not wait behind a backlog of peer letters: a direct
    /// charge — the person's order, Abraxas's brief — is taken first, alone.
    #[test]
    fn a_direct_charge_goes_ahead_of_a_letter_backlog_and_runs_alone() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-direct-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let mut queue: Vec<String> = (0..30).map(letter).collect();
        queue.push("Run the fee audit now.".into());
        owing_god(&store, &registry, "d2d2", json!(queue));
        let asked = std::sync::Mutex::new(Vec::<String>::new());
        pass_spending(
            &registry,
            &store,
            &origin.id,
            1,
            |_, _, god, being, message| {
                asked.lock().unwrap().push(message.to_string());
                scripted(god, being, message)
            },
        );
        assert_eq!(asked.into_inner().unwrap(), vec!["Run the fee audit now."]);
        std::fs::remove_dir_all(&root).ok();
    }

    /// A push is the operator's explicit order for the next turn. Promoting
    /// an urgent item used to wipe the pushed batch, so the lever that was
    /// pulled never took effect at all.
    #[test]
    fn a_pushed_batch_is_not_wiped_by_promotion() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-pushkeep-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(
            &store,
            &registry,
            "d3d3",
            json!(["first", "second", "priority: high\nthe audit"]),
        );
        crate::workspace::push_queue(&god, &["1".into()], Some(2)).unwrap();
        let asked = std::sync::Mutex::new(Vec::<String>::new());
        pass_spending(
            &registry,
            &store,
            &origin.id,
            1,
            |_, _, god, being, message| {
                asked.lock().unwrap().push(message.to_string());
                scripted(god, being, message)
            },
        );
        assert_eq!(asked.into_inner().unwrap(), vec!["first\n\nsecond"]);
        assert_eq!(
            agent(&god, 1)["queue"],
            json!(["priority: high\nthe audit"])
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// A rite cast at a God mid-turn waited for the turn to end — up to the
    /// whole turn budget, and on the old host three hours — before it did
    /// anything. The host holding the God now applies its rites and mail
    /// while the turn runs.
    #[test]
    fn a_rite_cast_during_a_turn_applies_before_the_turn_ends() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-midturn-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "d4d4", json!(["a long turn"]));
        let seen = std::sync::atomic::AtomicBool::new(false);
        pass_spending(
            &registry,
            &store,
            &origin.id,
            1,
            |_, _, god_id, being, message| {
                crate::delivery::post(
                    &god.join("universe").join("inbox"),
                    &[crate::Rite::Charge {
                        god: god_id.into(),
                        being: "5".into(),
                        message: "Abraxas's order".into(),
                    }],
                )
                .unwrap();
                let began = std::time::Instant::now();
                while began.elapsed() < std::time::Duration::from_secs(3) {
                    if agent(&god, 5)["queue"] == json!(["Abraxas's order"]) {
                        seen.store(true, std::sync::atomic::Ordering::SeqCst);
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                scripted(god_id, being, message)
            },
        );
        assert!(seen.into_inner(), "the rite waited for the turn to end");
        std::fs::remove_dir_all(&root).ok();
    }

    /// A host handing over to a rebuilt binary waits for its round, and a
    /// round that kept taking turns held the old build for its whole budget.
    /// Once the store stops taking, the round starts nothing new.
    #[test]
    fn a_round_stops_taking_once_its_host_hands_over() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-handover-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let charges: Vec<String> = (0..6).map(|n| format!("charge {n}")).collect();
        owing_god(&store, &registry, "d5d5", json!(charges));
        let asked = std::sync::Mutex::new(0usize);
        pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                *asked.lock().unwrap() += 1;
                stop_taking(&store);
                scripted(god, being, message)
            },
        );
        assert_eq!(
            *asked.lock().unwrap(),
            1,
            "the turn in flight ends; no new one starts"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// FIX 1 — the turn timeout ladder. A manager turn hung twenty minutes
    /// holding its God while its court's queues waited (2026-10-09 00:32Z).
    /// A turn that passes its ceiling is evicted: the God stops waiting on
    /// it, the claimed charge goes back to the head of the queue, the being
    /// reads idle, the timeout is in the dispatch log — and the charge runs
    /// again in the same pass once the hung turn has let go.
    #[test]
    fn a_hung_turn_is_evicted_at_its_ceiling_and_its_charge_runs_again() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-ceiling-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "e1e1", json!(["the charge that hangs"]));
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["turn_ceiling_s"] = json!(1);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let asked = std::sync::Mutex::new(Vec::<String>::new());
        let began = std::time::Instant::now();
        let runs = pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                if being != "1" {
                    return scripted(god, being, message);
                }
                let first = {
                    let mut asked = asked.lock().unwrap();
                    asked.push(message.to_string());
                    asked.len() == 1
                };
                if first {
                    // Hung: no step, no answer, for four seconds.
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    return Dispatch {
                        answer: Ok("a late answer from the hung turn".into()),
                        ..scripted(god, being, message)
                    };
                }
                scripted(god, being, message)
            },
        );
        let log =
            std::fs::read_to_string(crate::universe_dir_in(&store).join("dispatch.log")).unwrap();
        assert!(
            log.contains("timeout e1e1/1"),
            "the timeout is recorded: {log}"
        );
        let asked = asked.into_inner().unwrap();
        assert_eq!(
            asked.len(),
            2,
            "the evicted charge ran again in the same pass: {asked:?}"
        );
        assert!(asked[1].starts_with("the charge that hangs"), "{asked:?}");
        assert!(
            runs.iter().any(|run| run.answer.as_deref() == Ok("done")),
            "the re-run answered"
        );
        assert!(
            !runs
                .iter()
                .any(|run| run.answer.as_deref() == Ok("a late answer from the hung turn")),
            "an evicted turn's late answer is not settled over the re-run"
        );
        assert_eq!(agent(&god, 1)["queue"], json!([]));
        assert_eq!(agent(&god, 1)["status"], "done");
        assert!(began.elapsed() < std::time::Duration::from_secs(15));
        std::fs::remove_dir_all(&root).ok();
    }

    /// FIX 5 — durable writes. A turn interrupted after it wrote a file and
    /// before it reported was parked for a person ("interrupted after tool
    /// actions ran"), so the work was done and the report lost. The next pass
    /// now completes it: the same charge runs again, told what already ran
    /// (the write's receipt included), and settles.
    #[test]
    fn an_interrupted_write_is_completed_on_replay() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-replay-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "e5e5", json!(["write the ledger file"]));
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // The corpse of a host that died mid-turn: claimed, running, no pid.
        state["agents"][1]["status"] = "running".into();
        state["agents"][1]["dispatch_claim"] = 1.into();
        state["agents"][1]["last_prompt"] = "write the ledger file".into();
        crate::atomic_write(&path, &state.to_string()).unwrap();
        std::fs::create_dir_all(god.join("headless")).unwrap();
        std::fs::write(
            god.join("headless").join("1.trace"),
            "write ledger.txt\ncreated ledger.txt: 3 lines · receipt: 42 bytes, sha256 \
             9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08 (read back from disk)\n",
        )
        .unwrap();
        let asked = std::sync::Mutex::new(Vec::<String>::new());
        pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                if being == "1" {
                    asked.lock().unwrap().push(message.to_string());
                }
                scripted(god, being, message)
            },
        );
        let asked = asked.into_inner().unwrap();
        assert_eq!(
            asked.len(),
            1,
            "the interrupted charge ran again: {asked:?}"
        );
        assert!(asked[0].starts_with("write the ledger file"), "{asked:?}");
        assert!(
            asked[0].contains("receipt: 42 bytes"),
            "the re-run is told what already ran, receipt included: {asked:?}"
        );
        let after = agent(&god, 1);
        assert_eq!(after["queue"], json!([]), "completed, not left queued");
        assert!(
            after["parked"].as_array().is_none_or(Vec::is_empty),
            "completed, not parked: {after}"
        );
        assert_eq!(after["status"], "done");
        std::fs::remove_dir_all(&root).ok();
    }

    /// FIX 1 — a turn blocked where no cancel reaches (a call that never
    /// returns) cannot hold its lane: once told to stop and given its grace,
    /// the lane lets go and the thread finishes alone.
    #[test]
    fn a_turn_that_ignores_its_cancel_is_let_go_after_its_grace() {
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let setter = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            setter.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let began = std::time::Instant::now();
        let answer = unless_cancelled(Some(cancel), std::time::Duration::from_millis(200), || {
            std::thread::sleep(std::time::Duration::from_secs(30));
            "never seen"
        });
        assert_eq!(answer, None);
        assert!(
            began.elapsed() < std::time::Duration::from_secs(3),
            "{:?}",
            began.elapsed()
        );
        assert_eq!(
            unless_cancelled(None, std::time::Duration::ZERO, || 7),
            Some(7)
        );
    }

    /// FIX 2 — a wedged round holding a claimed charge. The host's self-heal
    /// abandons the round: the hung turn is told to stop and its claim is
    /// released, the next round's sweep puts the charge back, it runs again
    /// and settles, and the old round's late answer is dropped, not settled
    /// over the new one.
    #[test]
    fn a_claim_held_by_a_wedged_round_survives_the_restart_and_runs_again() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-wedge-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(
            &store,
            &registry,
            "f3f3",
            json!(["the claimed charge", "the next charge"]),
        );
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["turn_ceiling_s"] = json!(3600);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let wedged_round = {
            let (store, origin) = (store.clone(), origin.id.clone());
            std::thread::spawn(move || {
                let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
                pass_with(&registry, &store, &origin, |_, _, god, being, message| {
                    if being == "1" {
                        std::thread::sleep(std::time::Duration::from_secs(3));
                        return Dispatch {
                            answer: Ok("a late answer from the wedged round".into()),
                            ..scripted(god, being, message)
                        };
                    }
                    scripted(god, being, message)
                })
            })
        };
        let began = std::time::Instant::now();
        while agent(&god, 1)["dispatch_claim"] != json!(1) {
            assert!(
                began.elapsed() < std::time::Duration::from_secs(5),
                "the round never claimed"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(1200));
        assert!(
            wedged(
                &[Registry::open_in(&crate::universe_dir_in(&store)).unwrap()],
                &store,
                0,
                std::time::Duration::from_secs(1)
            )
            .is_some(),
            "a round that moved nothing for a second while work waits reads as wedged"
        );
        assert_eq!(
            abandon_round(&store),
            1,
            "the hung turn's claim is released"
        );
        let asked = std::sync::Mutex::new(Vec::<String>::new());
        while agent(&god, 1)["queue"] != json!([]) {
            assert!(
                began.elapsed() < std::time::Duration::from_secs(20),
                "{}",
                agent(&god, 1)
            );
            pass_with(
                &registry,
                &store,
                &origin.id,
                |_, _, god, being, message| {
                    if being == "1" {
                        asked.lock().unwrap().push(message.to_string());
                    }
                    scripted(god, being, message)
                },
            );
        }
        let asked = asked.into_inner().unwrap();
        assert!(
            asked.iter().any(|m| m.starts_with("the claimed charge")),
            "{asked:?}"
        );
        let runs = wedged_round.join().unwrap();
        assert!(
            !runs
                .iter()
                .any(|run| run.answer.as_deref() == Ok("a late answer from the wedged round")),
            "the abandoned round settles nothing"
        );
        let log =
            std::fs::read_to_string(crate::universe_dir_in(&store).join("dispatch.log")).unwrap();
        assert!(log.contains("late f3f3/1"), "{log}");
        assert_eq!(agent(&god, 1)["status"], "done", "{}", agent(&god, 1));
        std::fs::remove_dir_all(&root).ok();
    }

    /// FIX 4 — one slow God never blocks the others. Two Gods in a round of
    /// two turns: one God's turn runs three seconds, the other owes three
    /// quick charges. The round used to spend its budget on the slow turn
    /// and the first quick one, then wait for the slow turn to end before
    /// anyone else could start — the quick God's queue sat behind it. The
    /// round now rolls over in place once only slow turns are in flight.
    /// Timed both ways on the same scratch universe.
    #[test]
    fn a_slow_god_does_not_hold_the_other_gods_turns() {
        fn scenario(
            slow_after: std::time::Duration,
        ) -> (std::time::Duration, usize, std::time::Duration) {
            let root = std::env::temp_dir().join(format!(
                "kaos-dispatch-slow-{}-{}",
                slow_after.as_millis(),
                crate::stamp()
            ));
            let store = root.join("store");
            std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
            let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
            let origin = registry.active();
            owing_god(&store, &registry, "a4a4", json!(["the slow build"]));
            let quick = owing_god(
                &store,
                &registry,
                "b4b4",
                json!(["quick one", "quick two", "quick three"]),
            );
            let began = std::time::Instant::now();
            let drained = std::sync::Mutex::new(None::<std::time::Duration>);
            let done = std::sync::atomic::AtomicUsize::new(0);
            pass_tuned(
                &registry,
                &store,
                &origin.id,
                Tuning {
                    budget: 2,
                    max_in_flight: 8,
                    slow_after,
                },
                |_, _, god, being, message| {
                    if god == "a4a4" && being == "1" {
                        std::thread::sleep(std::time::Duration::from_secs(3));
                    } else if god == "b4b4" && being == "1" {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        if done.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == 3 {
                            *drained.lock().unwrap() = Some(began.elapsed());
                        }
                    }
                    scripted(god, being, message)
                },
            );
            let whole = began.elapsed();
            let left = agent(&quick, 1)["queue"].as_array().map_or(0, Vec::len);
            let at = drained.into_inner().unwrap().unwrap_or(whole);
            std::fs::remove_dir_all(&root).ok();
            (at, left, whole)
        }
        // Before: no turn ever counts slow, as the round worked until now.
        let (before_at, before_left, before_pass) = scenario(std::time::Duration::from_secs(3600));
        // After: a turn past 300 ms stops holding the round.
        let (after_at, after_left, after_pass) = scenario(std::time::Duration::from_millis(300));
        eprintln!(
            "FIX 4 timings — before: the quick God had {before_left} of 3 charge(s) left when the {:.2}s pass ended; \
             after: all 3 answered at {:.2}s while the slow God's turn ran (pass {:.2}s)",
            before_pass.as_secs_f64(),
            after_at.as_secs_f64(),
            after_pass.as_secs_f64(),
        );
        assert!(
            before_left > 0,
            "the old round left the quick God waiting behind the slow one"
        );
        assert_eq!(after_left, 0, "the quick God's queue drained");
        assert!(
            after_at < std::time::Duration::from_millis(2500),
            "and drained while the slow turn still ran: {after_at:?}"
        );
        let _ = before_at;
    }

    /// FIX 4 — the global bound: never more turns in flight across Gods
    /// than the round allows, however many Gods owe work.
    #[test]
    fn turns_in_flight_across_gods_never_pass_the_global_bound() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-bound-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        for id in ["c6c6", "c7c7", "c8c8", "c9c9"] {
            owing_god(&store, &registry, id, json!(["one", "two"]));
        }
        let now = std::sync::atomic::AtomicUsize::new(0);
        let most = std::sync::atomic::AtomicUsize::new(0);
        pass_tuned(
            &registry,
            &store,
            &origin.id,
            Tuning {
                budget: 16,
                max_in_flight: 2,
                slow_after: std::time::Duration::from_secs(3600),
            },
            |_, _, god, being, message| {
                let running = now.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                most.fetch_max(running, std::sync::atomic::Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(150));
                now.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                scripted(god, being, message)
            },
        );
        let most = most.into_inner();
        assert!(most <= 2, "{most} turns ran at once");
        assert_eq!(most, 2, "and the bound was used");
        std::fs::remove_dir_all(&root).ok();
    }

    /// FIX 6 — a charge the person wants now runs at once, beside a court
    /// whose lanes are full, and is told to work in an imaginary plane.
    #[test]
    fn a_charge_wanted_now_skips_the_backlog_and_is_sent_to_a_plane() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-now-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "a6a6", json!(["slow court work"]));
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // One lane, held by a slow turn; the person's charge arrives behind it.
        state["lanes"] = json!(1);
        state["agents"][5]["queue"] =
            json!(["MESSAGE from the person.\nRun the release check now, I'm waiting."]);
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let began = std::time::Instant::now();
        let started = std::sync::Mutex::new(Vec::<(String, std::time::Duration, String)>::new());
        pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                started.lock().unwrap().push((
                    being.to_string(),
                    began.elapsed(),
                    message.to_string(),
                ));
                if being == "1" {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                }
                scripted(god, being, message)
            },
        );
        let started = started.into_inner().unwrap();
        let now = started
            .iter()
            .find(|(being, _, _)| being == "5")
            .expect("the person's charge ran");
        assert!(
            now.1 < std::time::Duration::from_millis(1000),
            "it did not wait for the lane: {started:?}"
        );
        assert!(
            now.2.contains("IMAGINARY PLANE — NOW OR PARALLEL"),
            "{}",
            now.2
        );
        assert!(now.2.contains("kaos plane open --mirror"), "{}", now.2);
        let log =
            std::fs::read_to_string(crate::universe_dir_in(&store).join("dispatch.log")).unwrap();
        assert!(log.contains("imaginary a6a6/5: Now"), "{log}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// Keep-alive: a permanent being's vigil fires with no window open. The
    /// Demiurge never fired vigils — only the desktop window did — so every
    /// watcher Abraxas consecrated to keep the work alive slept all night
    /// (2026-10-09: 24 vigils across 8 Gods, 22 never fired). A due vigil is
    /// queued and run by the pass; a busy being, a held branch and a God with
    /// dispatch off are left alone, and a quiet answer wakes nobody.
    #[test]
    fn a_due_vigil_runs_headless_and_a_quiet_one_wakes_nobody() {
        let root = std::env::temp_dir().join(format!("kaos-dispatch-vigil-{}", crate::stamp()));
        let store = root.join("store");
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        let registry = Registry::open_in(&crate::universe_dir_in(&store)).unwrap();
        let origin = registry.active();
        let god = owing_god(&store, &registry, "a7a7", json!([]));
        let path = god.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        state["agents"][1]["vigil"] = json!({"every": 60, "charge": "Check the build.", "last": 0});
        // Held branch: never fires.
        state["agents"][3]["vigil"] = json!({"every": 60, "charge": "Held watch.", "last": 0});
        // Busy: work queued already, the vigil waits.
        state["agents"][5]["queue"] = json!(["real work"]);
        state["agents"][5]["vigil"] = json!({"every": 60, "charge": "Busy watch.", "last": 0});
        crate::atomic_write(&path, &state.to_string()).unwrap();
        let asked = std::sync::Mutex::new(Vec::<(String, String)>::new());
        pass_with(
            &registry,
            &store,
            &origin.id,
            |_, _, god, being, message| {
                asked
                    .lock()
                    .unwrap()
                    .push((being.to_string(), message.to_string()));
                Dispatch {
                    answer: Ok(if being == "1" {
                        "nothing".into()
                    } else {
                        "done".into()
                    }),
                    ..scripted(god, being, message)
                }
            },
        );
        let asked = asked.into_inner().unwrap();
        let vigil = asked
            .iter()
            .find(|(being, _)| being == "1")
            .expect("the vigil ran headless");
        assert!(
            vigil.1.starts_with("VIGIL") && vigil.1.contains("Check the build."),
            "{}",
            vigil.1
        );
        assert!(
            !asked.iter().any(|(_, m)| m.contains("Held watch.")),
            "a held branch keeps no watch: {asked:?}"
        );
        let work = asked.iter().position(|(_, m)| m == "real work").unwrap();
        let watch = asked.iter().position(|(_, m)| m.contains("Busy watch."));
        assert!(
            watch.is_none_or(|watch| watch > work),
            "a vigil never jumps queued work: {asked:?}"
        );
        let scribe = agent(&god, 1);
        assert!(
            scribe["vigil"]["last"].as_u64().unwrap() > 0,
            "the firing is recorded"
        );
        assert!(
            !asked
                .iter()
                .any(|(being, m)| being == "0" && m.contains("REPORT FROM worker 1")),
            "a quiet vigil does not wake its manager: {asked:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
