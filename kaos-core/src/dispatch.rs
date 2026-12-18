//! The dispatch protocol (MULTIVERSE §08, lines 193–197).
//!
//! The ORDER the plan freezes is the whole point of this module, and the
//! tests below assert it rather than describe it:
//!
//! 1. the [`Request`] and its [`Decision`] are persisted as [`Event`]s;
//! 2. capacity is reserved and a [`Lease`] — carrying the capacity token and
//!    the idempotency key — is written *before* anything is dispatched;
//! 3. the attempt [`Event`] is recorded *before* the Pneuma turn;
//! 4. the [`Receipt`] is committed durably (append + flush + `fsync`) *before*
//!    dependent cells are woken.
//!
//! # The Pneuma seam
//!
//! The turn itself lives in `crate::pneuma`, which this module must not edit.
//! It is reached through the narrow [`PneumaTurn`] trait, which is
//! implemented for any closure, so the protocol is testable with no model and
//! `pneuma.rs` stays untouched.
//!
//! # Contract seam
//!
//! Every record serialized here is the frozen contract in
//! [`crate::contracts`]; nothing is re-derived locally. The contract's JSON is
//! the crate's std-only [`Json`], so no `serde` dependency is required and no
//! manifest is edited.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::contracts::{
    canonical_json, capacity_token, digest_of, Decision, DecisionOutcome, Durability, Event, Json,
    Lease, LeaseState, Receipt, Request, RunState, SCHEMA_VERSION, Serialize as _,
};

/// The frozen idempotency key from contract message #502, spelled exactly:
/// `sha256:{operation_id}:{attempt}:{input_digest}`.
///
/// This is the seam's one place that mints a key; no other local recipe is
/// permitted. The shared contract helper in `crate::contracts` still hashes
/// the triple — that divergence is owned by the contract module's maintainer
/// and is reported upstream, not re-derived here twice.
#[must_use]
pub fn frozen_idempotency_key(operation_id: &str, attempt: u32, input_digest: &str) -> String {
    format!("sha256:{operation_id}:{attempt}:{input_digest}")
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Everything the protocol can refuse.
#[derive(Debug)]
pub enum DispatchError {
    /// The state machine rejected the move (`ready -> running`, say).
    IllegalTransition { from: RunState, to: RunState },
    /// The authorization was not `Allowed`.
    Denied {
        /// What the policy said instead.
        outcome: DecisionOutcome,
        /// Who said it.
        actor: String,
    },
    /// Capacity could not be reserved for the request.
    Capacity(String),
    /// The run log refused an append.
    Log(String),
    /// The Pneuma turn failed.
    Turn(String),
    /// Dependent cells were woken before the receipt was durable.
    ReceiptNotDurable,
    /// No such operation was ever requested.
    Unknown(String),
}

impl std::fmt::Display for DispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IllegalTransition { from, to } => {
                write!(f, "illegal transition {from:?} -> {to:?}")
            }
            Self::Denied { actor, .. } => write!(f, "dispatch denied by {actor}"),
            Self::Capacity(why) => write!(f, "capacity refused: {why}"),
            Self::Log(why) => write!(f, "run log refused the append: {why}"),
            Self::Turn(why) => write!(f, "the pneuma turn failed: {why}"),
            Self::ReceiptNotDurable => {
                write!(f, "the receipt is not durable; dependents must not be woken")
            }
            Self::Unknown(op) => write!(f, "no such operation: {op}"),
        }
    }
}

impl std::error::Error for DispatchError {}

// ---------------------------------------------------------------------------
// The state machine
// ---------------------------------------------------------------------------

/// The legal moves of the dispatch state machine (plan §08).
///
/// `ready -> requested -> held -> authorized -> running -> succeeded |
/// failed | cancelled | uncertain`. Cancellation is available from every
/// un-run state, and `uncertain` is the one state an external write may leave
/// behind and the one a recovery may clear by adopting a probed result.
#[must_use]
pub fn legal_transition(from: RunState, to: RunState) -> bool {
    use RunState::{
        Authorized, Cancelled, Failed, Held, Ready, Requested, Running, Succeeded, Uncertain,
    };
    matches!(
        (from, to),
        (Ready, Requested)
            | (Requested, Held)
            | (Requested, Authorized)
            | (Held, Authorized)
            | (Authorized, Running)
            | (Running, Succeeded)
            | (Running, Failed)
            | (Running, Cancelled)
            | (Running, Uncertain)
            | (Uncertain, Succeeded)
            | (Uncertain, Failed)
            | (Ready, Cancelled)
            | (Requested, Cancelled)
            | (Held, Cancelled)
            | (Authorized, Cancelled)
    )
}

/// Where the dispatch stands in the order the plan fixes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// The request was persisted.
    Request,
    /// The authorization was persisted.
    Decision,
    /// Capacity was reserved and the lease was written.
    Lease,
    /// The attempt was recorded, before the turn.
    Attempt,
    /// The receipt was committed durably.
    Receipt,
    /// Dependent cells were woken, after the commitment.
    Wake,
}

// ---------------------------------------------------------------------------
// The event log seam
// ---------------------------------------------------------------------------

/// A durable, append-only event log.
///
/// The real run log in `crate::run_log` implements this; the one-line impl
/// attaches here when that module lands, and nothing else changes.
pub trait EventLog {
    /// Append one event. A [`Durability::Committed`] append returns only once
    /// the bytes are on the disk.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::Log`] if the append or its sync fails.
    fn append(&mut self, event: Event) -> Result<(), DispatchError>;

    /// The durable prefix, in sequence order.
    #[must_use]
    fn events(&self) -> Vec<Event>;

    /// The sequence the next appended event must carry.
    #[must_use]
    fn next_sequence(&self) -> u64;
}

/// A file-backed log: one canonical JSON event per line, synced on commit.
#[derive(Debug)]
pub struct FileEventLog {
    path: PathBuf,
    file: std::fs::File,
    sequence: u64,
    /// Events appended by this process. The contract is std-only ([`Json`] has
    /// no parser), so a re-opened log reports the events it wrote itself.
    events: Vec<Event>,
}

impl FileEventLog {
    /// Open (creating if absent) the log at `path`, continuing its sequence.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::Log`] if the file cannot be opened or read.
    pub fn open(path: &Path) -> Result<Self, DispatchError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| DispatchError::Log(e.to_string()))?;
        }
        let existing = std::fs::read_to_string(path).unwrap_or_default();
        let sequence = existing.lines().filter(|line| !line.is_empty()).count() as u64;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| DispatchError::Log(e.to_string()))?;
        Ok(Self {
            path: path.to_path_buf(),
            file,
            sequence,
            events: Vec::new(),
        })
    }

    /// The file the log lives in.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl EventLog for FileEventLog {
    fn append(&mut self, event: Event) -> Result<(), DispatchError> {
        if event.sequence != self.sequence + 1 {
            return Err(DispatchError::Log(format!(
                "sequence {} does not follow {}",
                event.sequence, self.sequence
            )));
        }
        let commit = matches!(event.durability, Durability::Committed);
        let line = canonical_json(&event).map_err(|e| DispatchError::Log(e.to_string()))?;
        self.file
            .write_all(line.as_bytes())
            .and_then(|()| self.file.write_all(b"\n"))
            .and_then(|()| self.file.flush())
            .map_err(|e| DispatchError::Log(e.to_string()))?;
        if commit {
            // The plan's word is "durable": the append is not done until the
            // bytes survive a crash, so the receipt is fsynced before it is
            // reported and long before any dependent cell is woken.
            self.file
                .sync_all()
                .map_err(|e| DispatchError::Log(e.to_string()))?;
        }
        self.sequence = event.sequence;
        self.events.push(event);
        Ok(())
    }

    fn events(&self) -> Vec<Event> {
        self.events.clone()
    }

    fn next_sequence(&self) -> u64 {
        self.sequence + 1
    }
}

/// An in-memory log, for tests and for embedders that keep their own store.
#[derive(Debug, Default, Clone)]
pub struct MemoryLog {
    /// Every appended event, in order.
    pub events: Vec<Event>,
}

impl EventLog for MemoryLog {
    fn append(&mut self, event: Event) -> Result<(), DispatchError> {
        if event.sequence != self.next_sequence() {
            return Err(DispatchError::Log(format!(
                "sequence {} does not follow {}",
                event.sequence,
                self.sequence()
            )));
        }
        self.events.push(event);
        Ok(())
    }

    fn events(&self) -> Vec<Event> {
        self.events.clone()
    }

    fn next_sequence(&self) -> u64 {
        self.sequence() + 1
    }
}

impl MemoryLog {
    fn sequence(&self) -> u64 {
        self.events
            .last()
            .map_or(0, |event| event.sequence)
    }
}

// ---------------------------------------------------------------------------
// Capacity
// ---------------------------------------------------------------------------

/// Tracked capacity, per plan §06: a lease is a named number of units of a
/// named kind (a cell slot, an agent turn, an external tool call).
#[derive(Clone, Debug, Default)]
pub struct CapacityBook {
    declared: BTreeMap<String, u64>,
    reserved: BTreeMap<String, u64>,
}

impl CapacityBook {
    /// An empty book.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Declare `units` of `kind` as available.
    ///
    /// # Errors
    ///
    /// Refuses a kind with no units in it.
    pub fn declare(&mut self, kind: &str, units: u64) -> Result<(), DispatchError> {
        if units == 0 {
            return Err(DispatchError::Capacity(format!(
                "kind {kind:?} must have at least one unit"
            )));
        }
        self.declared.insert(kind.to_string(), units);
        Ok(())
    }

    /// Reserve `units` of `kind`.
    ///
    /// # Errors
    ///
    /// Refuses an undeclared kind or an overdraw.
    pub fn reserve(&mut self, kind: &str, units: u64) -> Result<(), DispatchError> {
        let declared = *self
            .declared
            .get(kind)
            .ok_or_else(|| DispatchError::Capacity(format!("kind {kind:?} was never declared")))?;
        let held = self.reserved.get(kind).copied().unwrap_or(0);
        if held + units > declared {
            return Err(DispatchError::Capacity(format!(
                "kind {kind:?} has {} free, {units} asked for",
                declared.saturating_sub(held)
            )));
        }
        self.reserved.insert(kind.to_string(), held + units);
        Ok(())
    }

    /// Give `units` of `kind` back.
    pub fn release(&mut self, kind: &str, units: u64) {
        let held = self.reserved.get(kind).copied().unwrap_or(0);
        self.reserved
            .insert(kind.to_string(), held.saturating_sub(units));
    }

    /// The units of `kind` still free.
    #[must_use]
    pub fn available(&self, kind: &str) -> u64 {
        let declared = self.declared.get(kind).copied().unwrap_or(0);
        declared.saturating_sub(self.reserved.get(kind).copied().unwrap_or(0))
    }
}

// ---------------------------------------------------------------------------
// The Pneuma seam
// ---------------------------------------------------------------------------

/// What the dispatch tells the turn, so the turn never has to guess and the
/// protocol never has to reach into `pneuma.rs`.
#[derive(Debug)]
pub struct TurnContext<'a> {
    /// The operation being dispatched.
    pub operation_id: &'a str,
    /// Which attempt this is.
    pub attempt: u32,
    /// The request as it was persisted.
    pub request: &'a Request,
    /// The lease that was written before the turn started.
    pub lease: &'a Lease,
    /// `sha256:` + hex, fixed before the turn so a re-issue collapses.
    pub idempotency_key: &'a str,
    /// The capacity token the lease was written under.
    pub capacity_token: &'a str,
    /// The sequence of the attempt event, already durable.
    pub attempt_sequence: u64,
}

/// The narrow seam onto `crate::pneuma`.
pub trait PneumaTurn {
    /// Take one turn. `log_prefix` is the durable prefix as of the moment the
    /// turn starts — the attempt event is already in it.
    ///
    /// # Errors
    ///
    /// Any turn failure is carried through as [`DispatchError::Turn`].
    fn take_turn(
        &mut self,
        context: &TurnContext<'_>,
        log_prefix: &[Event],
    ) -> Result<Receipt, String>;
}

impl<F> PneumaTurn for F
where
    F: FnMut(&TurnContext<'_>, &[Event]) -> Result<Receipt, String>,
{
    fn take_turn(
        &mut self,
        context: &TurnContext<'_>,
        log_prefix: &[Event],
    ) -> Result<Receipt, String> {
        self(context, log_prefix)
    }
}

// ---------------------------------------------------------------------------
// The protocol
// ---------------------------------------------------------------------------

/// One operation as the protocol sees it.
#[derive(Clone, Debug)]
pub struct DispatchRun {
    /// The operation this run belongs to.
    pub operation_id: String,
    /// The request as persisted.
    pub request: Request,
    /// Where the state machine is.
    pub state: RunState,
    /// The authorization, once persisted.
    pub decision: Option<Decision>,
    /// The lease, once reserved.
    pub lease: Option<Lease>,
    /// The receipt, once committed.
    pub receipt: Option<Receipt>,
    /// True only after a durable append of the receipt.
    pub receipt_committed: bool,
    /// True only after the wake event is durable.
    pub dependents_woken: bool,
    /// `sha256:` + hex, fixed at request time and reused on every re-issue.
    pub idempotency_key: String,
    /// The capacity token the lease was written under.
    pub capacity_token: String,
    /// The order the steps were taken in, for the order assertions.
    pub order: Vec<Step>,
}

/// The dispatch protocol over a durable event log.
#[derive(Debug)]
pub struct DispatchProtocol<L: EventLog> {
    log: L,
    capacity: CapacityBook,
    runs: BTreeMap<String, DispatchRun>,
    /// operation -> sequence of the last event appended for it.
    causal: BTreeMap<String, u64>,
    /// operation -> the cells downstream of it.
    dependents: BTreeMap<String, Vec<String>>,
}

impl<L: EventLog> DispatchProtocol<L> {
    /// Wrap a log.
    pub fn new(log: L) -> Self {
        Self {
            log,
            capacity: CapacityBook::new(),
            runs: BTreeMap::new(),
            causal: BTreeMap::new(),
            dependents: BTreeMap::new(),
        }
    }

    /// The log, for inspection.
    #[must_use]
    pub fn log(&self) -> &L {
        &self.log
    }

    /// The log, mutably.
    pub fn log_mut(&mut self) -> &mut L {
        &mut self.log
    }

    /// The capacity book, mutably.
    pub fn capacity_mut(&mut self) -> &mut CapacityBook {
        &mut self.capacity
    }

    /// One run, if it was ever requested.
    #[must_use]
    pub fn run(&self, operation_id: &str) -> Option<&DispatchRun> {
        self.runs.get(operation_id)
    }

    /// Every run seen so far.
    #[must_use]
    pub fn runs(&self) -> &BTreeMap<String, DispatchRun> {
        &self.runs
    }

    /// Name the cells downstream of an operation.
    pub fn register_dependents(&mut self, operation_id: &str, cells: Vec<String>) {
        self.dependents.insert(operation_id.to_string(), cells);
    }

    fn append(
        &mut self,
        operation_id: &str,
        payload: Json,
        durability: Durability,
    ) -> Result<u64, DispatchError> {
        let sequence = self.log.next_sequence();
        let causal_parent = self.causal.get(operation_id).copied();
        let event = Event {
            sequence,
            causal_parent,
            payload_version: SCHEMA_VERSION,
            durability,
            payload,
        };
        self.log.append(event)?;
        self.causal.insert(operation_id.to_string(), sequence);
        Ok(sequence)
    }

    fn transition(&mut self, operation_id: &str, to: RunState) -> Result<RunState, DispatchError> {
        let from = self
            .runs
            .get(operation_id)
            .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?
            .state
            .clone();
        if !legal_transition(from.clone(), to.clone()) {
            return Err(DispatchError::IllegalTransition { from, to });
        }
        if let Some(run) = self.runs.get_mut(operation_id) {
            run.state = to.clone();
        }
        Ok(to)
    }

    /// (a) Persist the request and move `ready -> requested`.
    ///
    /// Idempotent: a request for an operation already known is a no-op, so a
    /// re-issue after a crash reuses the recorded idempotency key.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::Log`] if the append fails.
    pub fn request(
        &mut self,
        request: Request,
        input_digest: &str,
    ) -> Result<String, DispatchError> {
        if let Some(existing) = self.runs.get(&request.operation_id) {
            return Ok(existing.idempotency_key.clone());
        }
        let operation_id = request.operation_id.clone();
        let key = frozen_idempotency_key(&operation_id, request.attempt, input_digest);
        // A run is born `ready`, and the only legal first move is
        // `ready -> requested`. The run must therefore exist in the map
        // BEFORE the transition is asked for it — registering it here is
        // what makes `transition` able to find it at all.
        self.runs.insert(
            operation_id.clone(),
            DispatchRun {
                operation_id: operation_id.clone(),
                request: request.clone(),
                state: RunState::Ready,
                decision: None,
                lease: None,
                receipt: None,
                receipt_committed: false,
                dependents_woken: false,
                idempotency_key: key.clone(),
                capacity_token: String::new(),
                order: Vec::new(),
            },
        );
        let state = match self.transition(&operation_id, RunState::Requested) {
            Ok(state) => state,
            Err(error) => {
                self.runs.remove(&operation_id);
                return Err(error);
            }
        };
        let payload = Json::obj(vec![
            ("kind", Json::s("request")),
            ("operation_id", Json::s(&operation_id)),
            (
                "parent_step",
                request
                    .parent_step
                    .clone()
                    .map(Json::Str)
                    .unwrap_or(Json::Null),
            ),
            ("scope", Json::s(&request.scope)),
            ("capability", Json::s(&request.capability)),
            ("arguments", request.arguments.clone()),
            ("attempt", Json::Int(i64::from(request.attempt))),
            ("input_digest", Json::s(input_digest)),
            ("idempotency_key", Json::s(&key)),
            ("state", state.to_json()),
        ]);
        self.append(&operation_id, payload, Durability::Committed)?;
        self.runs.insert(
            operation_id.clone(),
            DispatchRun {
                operation_id,
                request,
                state,
                decision: None,
                lease: None,
                receipt: None,
                receipt_committed: false,
                dependents_woken: false,
                idempotency_key: key.clone(),
                capacity_token: String::new(),
                order: vec![Step::Request],
            },
        );
        Ok(key)
    }

    /// (a) Persist the authorization. `Allowed` moves to `authorized`, `Held`
    /// parks the run, `Refused` fails it.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::IllegalTransition`] for a move the machine
    /// does not allow, or [`DispatchError::Log`] on a bad append.
    pub fn authorize(
        &mut self,
        operation_id: &str,
        decision: Decision,
    ) -> Result<RunState, DispatchError> {
        let to = match &decision.decision {
            DecisionOutcome::Allowed => RunState::Authorized,
            DecisionOutcome::Held => RunState::Held,
            DecisionOutcome::Refused => RunState::Failed,
        };
        let state = self.transition(operation_id, to)?;
        let payload = Json::obj(vec![
            ("kind", Json::s("decision")),
            ("operation_id", Json::s(operation_id)),
            ("decision", decision.decision.to_json()),
            ("policy_revision", Json::s(&decision.policy_revision)),
            ("approved_scope", Json::s(&decision.approved_scope)),
            ("actor", Json::s(&decision.actor)),
            (
                "expires_at",
                decision
                    .expires_at
                    .clone()
                    .map(Json::Str)
                    .unwrap_or(Json::Null),
            ),
            ("state", state.to_json()),
        ]);
        self.append(operation_id, payload, Durability::Committed)?;
        let run = self
            .runs
            .get_mut(operation_id)
            .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
        run.decision = Some(decision);
        run.order.push(Step::Decision);
        Ok(state)
    }

    /// (b) Reserve capacity and write the lease, carrying the capacity token
    /// and the idempotency key, BEFORE anything is dispatched. Idempotent: a
    /// second call returns the lease already written.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::IllegalTransition`] unless the run is
    /// authorized, [`DispatchError::Capacity`] if the reservation fails, or
    /// [`DispatchError::Log`] on a bad append.
    pub fn reserve(
        &mut self,
        operation_id: &str,
        units: u64,
        holder: &str,
        acquired_at: String,
        expires_at: String,
    ) -> Result<Lease, DispatchError> {
        let (state, scope, key, decision) = {
            let run = self
                .runs
                .get(operation_id)
                .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
            if let Some(lease) = &run.lease {
                return Ok(lease.clone());
            }
            (
                run.state.clone(),
                run.request.scope.clone(),
                run.idempotency_key.clone(),
                run.decision.clone(),
            )
        };
        if !matches!(state, RunState::Authorized) {
            return Err(DispatchError::IllegalTransition {
                from: state,
                to: RunState::Running,
            });
        }
        let decision = decision.ok_or_else(|| DispatchError::Denied {
            outcome: DecisionOutcome::Held,
            actor: "the protocol".to_string(),
        })?;
        let token = capacity_token(operation_id, &scope, &decision.policy_revision);
        self.capacity.reserve(&scope, units)?;
        let lease = Lease {
            lease_id: format!("lease-{}", token.trim_start_matches("sha256:")),
            holder: holder.to_string(),
            capacity_reservation: units,
            acquired_at,
            expires_at,
            state: LeaseState::Reserved,
        };
        let payload = Json::obj(vec![
            ("kind", Json::s("lease")),
            ("operation_id", Json::s(operation_id)),
            ("lease", lease.to_json()),
            ("capacity_token", Json::s(&token)),
            ("idempotency_key", Json::s(&key)),
        ]);
        self.append(operation_id, payload, Durability::Committed)?;
        let run = self
            .runs
            .get_mut(operation_id)
            .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
        run.capacity_token = token;
        run.lease = Some(lease.clone());
        run.order.push(Step::Lease);
        Ok(lease)
    }

    /// (c) Record the attempt and move `authorized -> running`. The attempt
    /// event is durable BEFORE the turn is called: a crash inside the turn
    /// leaves a recorded attempt, which is what recovery case (2) reads.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::IllegalTransition`] unless the run is
    /// authorized with a lease, or [`DispatchError::Log`] on a bad append.
    pub fn begin_attempt(&mut self, operation_id: &str, holder: &str) -> Result<u64, DispatchError> {
        let (key, lease_id, has_lease, attempt, scope) = {
            let run = self
                .runs
                .get(operation_id)
                .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
            (
                run.idempotency_key.clone(),
                run.lease.as_ref().map(|lease| lease.lease_id.clone()),
                run.lease.is_some(),
                run.request.attempt,
                run.request.scope.clone(),
            )
        };
        if !has_lease {
            return Err(DispatchError::Capacity(
                "no lease was reserved before the dispatch".to_string(),
            ));
        }
        self.transition(operation_id, RunState::Running)?;
        let payload = Json::obj(vec![
            ("kind", Json::s("attempt")),
            ("operation_id", Json::s(operation_id)),
            ("attempt", Json::Int(i64::from(attempt))),
            ("holder", Json::s(holder)),
            (
                "lease_id",
                lease_id.clone().map(Json::Str).unwrap_or(Json::Null),
            ),
            ("idempotency_key", Json::s(&key)),
            ("scope", Json::s(&scope)),
        ]);
        let sequence = self.append(operation_id, payload, Durability::Committed)?;
        let run = self
            .runs
            .get_mut(operation_id)
            .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
        if let Some(lease) = run.lease.as_mut() {
            lease.state = LeaseState::Active;
        }
        run.order.push(Step::Attempt);
        Ok(sequence)
    }

    /// (c)+(d) Take the turn and commit its receipt. The turn is called only
    /// after the attempt is durable; the receipt is committed durably before
    /// this returns, and `wake_dependents` must be called after it.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::Turn`] if the turn fails, or any error
    /// [`begin_attempt`](Self::begin_attempt) or
    /// [`commit_receipt`](Self::commit_receipt) can raise.
    pub fn dispatch<F: PneumaTurn>(
        &mut self,
        operation_id: &str,
        turn: &mut F,
    ) -> Result<Receipt, DispatchError> {
        let attempt_sequence = self.begin_attempt(operation_id, "dispatch")?;
        let (request, lease, key, token, attempt) = {
            let run = self
                .runs
                .get(operation_id)
                .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
            let lease = run.lease.clone().ok_or_else(|| {
                DispatchError::Capacity("no lease was reserved before the dispatch".to_string())
            })?;
            (
                run.request.clone(),
                lease,
                run.idempotency_key.clone(),
                run.capacity_token.clone(),
                run.request.attempt,
            )
        };
        let receipt = {
            let context = TurnContext {
                operation_id,
                attempt,
                request: &request,
                lease: &lease,
                idempotency_key: &key,
                capacity_token: &token,
                attempt_sequence,
            };
            let prefix = self.log.events();
            turn.take_turn(&context, &prefix)
                .map_err(DispatchError::Turn)?
        };
        self.commit_receipt(operation_id, receipt.clone())?;
        Ok(receipt)
    }

    /// (d) Commit the receipt DURABLY and only then return. The append is
    /// fsynced, so a caller that has this `Ok` may wake dependents knowing the
    /// receipt survived. Idempotent: re-committing the same receipt returns the
    /// sequence already written instead of doubling it.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::IllegalTransition`] unless the run is running
    /// or uncertain, or [`DispatchError::Log`] if the append or its sync fails.
    pub fn commit_receipt(
        &mut self,
        operation_id: &str,
        receipt: Receipt,
    ) -> Result<u64, DispatchError> {
        let already = {
            let run = self
                .runs
                .get(operation_id)
                .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
            if run.receipt_committed {
                match (&run.receipt, digest_of(&receipt)) {
                    (Some(existing), Ok(fresh)) => match digest_of(existing) {
                        Ok(existing) if existing == fresh => {
                            Some(*self.causal.get(operation_id).unwrap_or(&0))
                        }
                        _ => None,
                    },
                    _ => None,
                }
            } else {
                None
            }
        };
        if let Some(sequence) = already {
            return Ok(sequence);
        }
        self.transition(operation_id, RunState::Succeeded)?;
        let scope = self
            .runs
            .get(operation_id)
            .map(|run| run.request.scope.clone())
            .unwrap_or_default();
        let payload = Json::obj(vec![
            ("kind", Json::s("receipt")),
            ("operation_id", Json::s(operation_id)),
            ("attempt", Json::Int(i64::from(receipt.attempt))),
            ("outcome", Json::s(&receipt.outcome)),
            ("value", receipt.value.clone().unwrap_or(Json::Null)),
            (
                "artifact",
                receipt.artifact.clone().map(Json::Str).unwrap_or(Json::Null),
            ),
            (
                "diagnostic",
                receipt
                    .diagnostic
                    .clone()
                    .map(Json::Str)
                    .unwrap_or(Json::Null),
            ),
            ("usage", receipt.usage.clone().unwrap_or(Json::Null)),
            ("started_at", Json::s(&receipt.started_at)),
            (
                "finished_at",
                receipt
                    .finished_at
                    .clone()
                    .map(Json::Str)
                    .unwrap_or(Json::Null),
            ),
        ]);
        let sequence = self.append(operation_id, payload, Durability::Committed)?;
        let units = self
            .runs
            .get(operation_id)
            .and_then(|run| run.lease.as_ref())
            .map_or(0, |lease| lease.capacity_reservation);
        self.capacity.release(&scope, units);
        let run = self
            .runs
            .get_mut(operation_id)
            .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
        if let Some(lease) = run.lease.as_mut() {
            lease.state = LeaseState::Released;
        }
        run.receipt = Some(receipt);
        run.receipt_committed = true;
        run.order.push(Step::Receipt);
        Ok(sequence)
    }

    /// Move a run to `cancelled` and persist it.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::IllegalTransition`] for a run that already
    /// finished, or [`DispatchError::Log`] on a bad append.
    pub fn cancel(&mut self, operation_id: &str) -> Result<(), DispatchError> {
        let state = self.transition(operation_id, RunState::Cancelled)?;
        let payload = Json::obj(vec![
            ("kind", Json::s("cancelled")),
            ("operation_id", Json::s(operation_id)),
            ("state", state.to_json()),
        ]);
        self.append(operation_id, payload, Durability::Committed)?;
        let run = self
            .runs
            .get_mut(operation_id)
            .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
        run.order.push(Step::Wake);
        Ok(())
    }

    /// (d) Wake the dependents — and ONLY after the receipt is durable. Call
    /// this after [`commit_receipt`](Self::commit_receipt); it refuses to run
    /// before that. Deduped by receipt: waking twice wakes once.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::ReceiptNotDurable`] if the receipt has not
    /// been committed, or [`DispatchError::Log`] on a bad append.
    pub fn wake_dependents(&mut self, operation_id: &str) -> Result<Vec<String>, DispatchError> {
        let (committed, already, key, digest) = {
            let run = self
                .runs
                .get(operation_id)
                .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
            let digest = run.receipt.as_ref().and_then(|r| digest_of(r).ok());
            (
                run.receipt_committed,
                run.dependents_woken,
                run.idempotency_key.clone(),
                digest,
            )
        };
        if !committed {
            return Err(DispatchError::ReceiptNotDurable);
        }
        if already {
            return Ok(Vec::new());
        }
        let cells = self
            .dependents
            .get(operation_id)
            .cloned()
            .unwrap_or_default();
        let payload = Json::obj(vec![
            ("kind", Json::s("wake")),
            ("operation_id", Json::s(operation_id)),
            ("receipt_digest", digest.map(Json::Str).unwrap_or(Json::Null)),
            (
                "cells",
                Json::Arr(cells.iter().map(Json::s).collect()),
            ),
            ("idempotency_key", Json::s(&key)),
        ]);
        self.append(operation_id, payload, Durability::Committed)?;
        let run = self
            .runs
            .get_mut(operation_id)
            .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
        run.dependents_woken = true;
        run.order.push(Step::Wake);
        Ok(cells)
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn request(operation_id: &str) -> Request {
        Request {
            operation_id: operation_id.to_string(),
            parent_step: Some("plan".to_string()),
            scope: "cell".to_string(),
            capability: "pneuma.turn".to_string(),
            arguments: Json::obj(vec![("prompt", Json::s("say hi"))]),
            attempt: 1,
            deadline: None,
            max_resource_allowance: Some(1),
        }
    }

    fn decision(outcome: DecisionOutcome) -> Decision {
        Decision {
            decision: outcome,
            policy_revision: "policy-7".to_string(),
            approved_scope: "cell".to_string(),
            actor: "god".to_string(),
            expires_at: None,
        }
    }

    fn receipt(operation_id: &str, attempt: u32) -> Receipt {
        Receipt {
            operation_id: operation_id.to_string(),
            attempt,
            outcome: "succeeded".to_string(),
            value: Some(Json::obj(vec![("text", Json::s("hi"))])),
            artifact: Some("artifacts/hi.txt".to_string()),
            diagnostic: None,
            usage: Some(Json::obj(vec![("tokens", Json::Int(3))])),
            started_at: "1970-01-01T00:00:00Z".to_string(),
            finished_at: Some("1970-01-01T00:00:01Z".to_string()),
        }
    }

    fn clock() -> String {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        format!("epoch+{seconds}")
    }

    fn temp_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir()
            .join(format!("kaos-core-dispatch-{}-{nanos}", std::process::id()))
            .join(format!("{tag}.jsonl"))
    }

    /// One authorized run, ready to reserve capacity for.
    fn authorized<L: EventLog>(protocol: &mut DispatchProtocol<L>, op: &str) {
        protocol
            .capacity_mut()
            .declare("cell", 4)
            .expect("declare");
        protocol
            .request(request(op), "input-digest")
            .expect("request");
        protocol
            .authorize(op, decision(DecisionOutcome::Allowed))
            .expect("authorize");
    }

    #[test]
    fn lease_and_idempotency_key_exist_before_dispatch() {
        let mut protocol = DispatchProtocol::new(MemoryLog::default());
        authorized(&mut protocol, "op-1");
        protocol
            .reserve("op-1", 1, "host", clock(), clock())
            .expect("reserve");

        let mut observed: Option<(String, String, String, usize)> = None;
        {
            let mut turn = |context: &TurnContext<'_>, prefix: &[Event]| {
                observed = Some((
                    context.lease.lease_id.clone(),
                    context.idempotency_key.to_string(),
                    context.capacity_token.to_string(),
                    prefix.len(),
                ));
                Ok(receipt(context.operation_id, context.attempt))
            };
            protocol.dispatch("op-1", &mut turn).expect("dispatch");
        }

        let (lease_id, key, token, prefix_len) = observed.expect("the turn ran");
        assert!(lease_id.starts_with("lease-"), "lease: {lease_id}");
        // The key is the frozen form per contract message #502, spelled
        // exactly — reproducible from (operation_id, attempt, input_digest)
        // alone, so a re-issue after a crash collapses onto the same key and
        // a placeholder like `idem:{fnv1a}` would fail this pinned comparison.
        assert_eq!(
            key,
            frozen_idempotency_key("op-1", 1, "input-digest"),
            "idempotency key: {key}"
        );
        assert_eq!(key, "sha256:op-1:1:input-digest", "idempotency key: {key}");
        assert_eq!(
            token,
            capacity_token("op-1", "cell", "policy-7"),
            "capacity token: {token}"
        );
        assert!(token.starts_with("sha256:"), "capacity token: {token}");
        // request + decision + lease + attempt were logged before the turn.
        assert_eq!(prefix_len, 4, "the durable prefix at turn time");

        let run = protocol.run("op-1").expect("run");
        assert_eq!(run.lease.as_ref().map(|l| l.lease_id.clone()), Some(lease_id));
        assert_eq!(run.idempotency_key, key);
        assert_eq!(run.order[..4], [Step::Request, Step::Decision, Step::Lease, Step::Attempt]);
    }

    #[test]
    fn attempt_is_recorded_before_the_turn() {
        let mut protocol = DispatchProtocol::new(MemoryLog::default());
        authorized(&mut protocol, "op-2");
        protocol
            .reserve("op-2", 1, "host", clock(), clock())
            .expect("reserve");

        let mut seen: Option<(u64, Option<Event>)> = None;
        {
            let mut turn = |context: &TurnContext<'_>, prefix: &[Event]| {
                let last = prefix.last().cloned();
                seen = Some((context.attempt_sequence, last));
                Ok(receipt(context.operation_id, context.attempt))
            };
            protocol.dispatch("op-2", &mut turn).expect("dispatch");
        }

        let (sequence, last) = seen.expect("the turn ran");
        let last = last.expect("the attempt event is already durable");
        assert_eq!(last.sequence, sequence, "the attempt event is the last one");
        assert_eq!(
            last.payload.get("kind").and_then(|k| k.as_str()),
            Some("attempt"),
            "the last durable event before the turn is the attempt"
        );
        let run = protocol.run("op-2").expect("run");
        let attempt_at = run.order.iter().position(|s| *s == Step::Attempt);
        let receipt_at = run.order.iter().position(|s| *s == Step::Receipt);
        assert!(attempt_at < receipt_at, "attempt precedes receipt: {:?}", run.order);
    }

    #[test]
    fn receipt_is_durable_before_dependents_wake() {
        let path = temp_path("durable");
        let mut protocol = DispatchProtocol::new(FileEventLog::open(&path).expect("open"));
        protocol.register_dependents("op-3", vec!["cell-b".to_string()]);
        authorized(&mut protocol, "op-3");
        protocol
            .reserve("op-3", 1, "host", clock(), clock())
            .expect("reserve");
        protocol.begin_attempt("op-3", "host").expect("attempt");

        // Before the receipt is committed, waking is refused outright.
        let refused = protocol.wake_dependents("op-3");
        assert!(
            matches!(refused, Err(DispatchError::ReceiptNotDurable)),
            "wake before commit must be refused, got {refused:?}"
        );

        protocol
            .commit_receipt("op-3", receipt("op-3", 1))
            .expect("commit");

        // The receipt is on the disk itself, not just in memory.
        let on_disk = std::fs::read_to_string(&path).expect("read back");
        assert!(
            on_disk.contains("\"kind\":\"receipt\""),
            "the receipt is in the file: {on_disk}"
        );

        let woken = protocol.wake_dependents("op-3").expect("wake");
        assert_eq!(woken, vec!["cell-b".to_string()]);
        let again = protocol.wake_dependents("op-3").expect("wake twice");
        assert!(again.is_empty(), "the wake is deduped by the receipt");
        let run = protocol.run("op-3").expect("run");
        assert_eq!(run.order.iter().filter(|s| **s == Step::Wake).count(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(Path::new("/tmp")));
    }

    #[test]
    fn illegal_transition_is_rejected() {
        // The law of the machine, stated once.
        assert!(legal_transition(RunState::Ready, RunState::Requested));
        assert!(legal_transition(RunState::Held, RunState::Authorized));
        assert!(legal_transition(RunState::Running, RunState::Uncertain));
        assert!(!legal_transition(RunState::Ready, RunState::Running));
        assert!(!legal_transition(RunState::Succeeded, RunState::Running));

        // And enforced: a request is not authorized, so it may not reserve.
        let mut protocol = DispatchProtocol::new(MemoryLog::default());
        protocol
            .capacity_mut()
            .declare("cell", 1)
            .expect("declare");
        protocol
            .request(request("op-4"), "input-digest")
            .expect("request");
        let early = protocol.reserve("op-4", 1, "host", clock(), clock());
        assert!(
            matches!(
                early,
                Err(DispatchError::IllegalTransition {
                    from: RunState::Requested,
                    to: RunState::Running
                })
            ),
            "reserving before authorization must be rejected, got {early:?}"
        );

        // A receipt may not be committed for a run that never ran.
        let early = protocol.commit_receipt("op-4", receipt("op-4", 1));
        assert!(
            matches!(early, Err(DispatchError::IllegalTransition { .. })),
            "committing a receipt for a never-dispatched run must be rejected, got {early:?}"
        );
    }
}
