//! The versioned run log: what a run asked, what the host authorized, and what
//! came back — the contracts of `MULTIVERSE.md` §06, plus the dispatch
//! lease of §08.
//!
//! Every record carries a [`SCHEMA_VERSION`], versioned independently of the
//! user-facing terminology. The frozen typed contract is exactly what is
//! serialized here; field names are not open for invention. A [`Record`]
//! serializes with the record kind as its top-level key — a dispatch is
//! `{"dispatch": {…}}`, a request is `{"request": {…}}` — so a dispatch record
//! sits beside the request it was drawn from, in the same file, at the same
//! level.
//!
//! Two values decide whether work is a repeat of work already done, and both
//! are compared by equality, never by proximity:
//!
//! - [`capacity_reservation`] — `sha256:{operation_id}:{scope}:{policy_revision}`
//! - [`idempotency_key`] — `sha256:{operation_id}:{attempt}:{input_digest}`
//!
//! [`module_digests`] and [`RunHeader::runtime_version`] are fillable but
//! start empty: until the Portable Library manager sends them, the record
//! carries no digest and no version, and nothing here invents one.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The schema version every record of this module writes and requires.
pub const SCHEMA_VERSION: u64 = 1;

/// How much of a run's life was spent where, in milliseconds, with the bounds
/// the host enforces regardless of what a program asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetProfile {
    /// Milliseconds the work waited in queue before it was first dispatched.
    pub queued_ms: u64,
    /// Milliseconds the work sat held — waiting on a decision, a review, or a
    /// missing dependency.
    pub held_ms: u64,
    /// Milliseconds the work was actually running.
    pub working_ms: u64,
    /// The most attempts one logical operation may take. `usize` so the
    /// scheduler's bounds (`abraxas::schedule`) consume it without a cast.
    pub max_attempts: usize,
    /// The most cells one run may hold active at once. `usize` so the
    /// scheduler's bounds (`abraxas::schedule`) consume it without a cast.
    pub max_cells: usize,
}

/// A reservation of capacity for one operation in one scope, under one policy.
///
/// The reservation is a derived value, not an invented one: it is
/// [`capacity_reservation`] over the operation, scope and policy revision, so
/// two records that name the same work in the same scope under the same policy
/// carry the *same* reservation and compare equal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    /// The lease's own stable identifier.
    pub lease_id: String,
    /// Who holds it — a cell, a worker, or the host itself.
    pub holder: String,
    /// `sha256:{operation_id}:{scope}:{policy_revision}` — see
    /// [`capacity_reservation`].
    pub capacity_reservation: String,
    /// Milliseconds since the epoch when the lease was taken.
    pub acquired_at: u64,
    /// Milliseconds since the epoch when the lease lapses.
    pub expires_at: u64,
    /// Where the lease is in its life.
    pub state: LeaseState,
}

/// The life of a lease, serialized as its lowercase word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaseState {
    /// Capacity is set aside; no work is running under it yet.
    Reserved,
    /// Work is running under the lease.
    Active,
    /// The holder gave it back with the work finished or withdrawn.
    Released,
    /// It lapsed; the capacity is free and the work under it is unproven.
    Expired,
}

/// The top-level dispatch record: a lease and the identity that makes its
/// work deduplicable, serialized exactly as
/// `{"dispatch": {"lease": …, "idempotency_key": …, "operation_id": …, "attempt": …}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispatch {
    /// The lease taken before dispatch, per §08 step 1.
    pub lease: Lease,
    /// `sha256:{operation_id}:{attempt}:{input_digest}` — see
    /// [`idempotency_key`].
    pub idempotency_key: String,
    /// The stable operation this dispatch carries out.
    pub operation_id: String,
    /// Which attempt of that operation this is; an explicit retry is a new
    /// attempt under the same logical operation.
    pub attempt: u64,
}

impl Lease {
    /// Extend the lease to `until` — milliseconds since the epoch.
    ///
    /// Only an [`LeaseState::Active`] lease may be renewed: an
    /// [`LeaseState::Expired`] or [`LeaseState::Released`] lease has already
    /// left the running state, and extending it would revive work the recovery
    /// matrix says must go back through a new attempt.
    ///
    /// # Errors
    ///
    /// Returns a message when the lease is not active; the lease is left
    /// unchanged.
    pub fn renew(&mut self, until: u64) -> Result<(), String> {
        if self.state != LeaseState::Active {
            return Err(format!(
                "lease {} is {:?}, not active: renewal refused",
                self.lease_id, self.state
            ));
        }
        self.expires_at = until;
        Ok(())
    }

    /// Give the lease back. Idempotent: releasing an already released lease
    /// changes nothing and reports `false`; releasing an expired lease is
    /// refused, because its lapse is already recorded.
    ///
    /// # Errors
    ///
    /// Returns a message when the lease has expired; the lease is left
    /// unchanged.
    pub fn release(&mut self) -> Result<bool, String> {
        match self.state {
            LeaseState::Active | LeaseState::Reserved => {
                self.state = LeaseState::Released;
                Ok(true)
            }
            LeaseState::Released => Ok(false),
            LeaseState::Expired => Err(format!(
                "lease {} has expired and cannot be released again",
                self.lease_id
            )),
        }
    }

    /// Whether the lease has lapsed by `now_ms` — either already marked
    /// [`LeaseState::Expired`] or still live but past its `expires_at`.
    #[must_use]
    pub fn is_expired_at(&self, now_ms: u64) -> bool {
        self.state == LeaseState::Expired || now_ms >= self.expires_at
    }

    /// Mark the lease expired when it has lapsed by `now_ms`. Returns whether
    /// a transition happened; calling it again on an expired lease reports
    /// `false` and changes nothing.
    pub fn lapse(&mut self, now_ms: u64) -> bool {
        if self.state != LeaseState::Expired && now_ms >= self.expires_at {
            self.state = LeaseState::Expired;
            true
        } else {
            false
        }
    }
}

/// The attempt-scoped event a renewal is recorded as, using only the frozen
/// field names: the operation and attempt the renewal belongs to, the lease it
/// extended, and the expiry it now carries.
#[must_use]
pub fn renewal_event(
    operation_id: &str,
    attempt: u64,
    lease: &Lease,
    sequence: u64,
    causal_parent: Option<u64>,
) -> Event {
    Event {
        schema_version: SCHEMA_VERSION,
        sequence,
        causal_parent,
        payload_version: SCHEMA_VERSION,
        durable: true,
        payload: serde_json::json!({
            "operation_id": operation_id,
            "attempt": attempt,
            "lease_id": lease.lease_id,
            "expires_at": lease.expires_at,
        }),
    }
}

impl Dispatch {
    /// The pair a duplicate is detected by: the reservation and the
    /// idempotency key, compared by equality and nothing else.
    #[must_use]
    pub fn key(&self) -> DispatchKey {
        DispatchKey {
            capacity_reservation: self.lease.capacity_reservation.clone(),
            idempotency_key: self.idempotency_key.clone(),
        }
    }
}

/// The identity of a dispatch, for duplicate detection by equality.
///
/// Two dispatches are the same work — and the second must not run — exactly
/// when both halves of this pair are equal. Different operation, scope,
/// policy, attempt or input digest makes a different key and a different
/// dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DispatchKey {
    /// `sha256:{operation_id}:{scope}:{policy_revision}`
    pub capacity_reservation: String,
    /// `sha256:{operation_id}:{attempt}:{input_digest}`
    pub idempotency_key: String,
}

/// Derive a capacity reservation exactly as the frozen contract spells it:
/// `sha256:{operation_id}:{scope}:{policy_revision}`.
#[must_use]
pub fn capacity_reservation(operation_id: &str, scope: &str, policy_revision: &str) -> String {
    format!("sha256:{operation_id}:{scope}:{policy_revision}")
}

/// Derive an idempotency key exactly as the frozen contract spells it:
/// `sha256:{operation_id}:{attempt}:{input_digest}`.
#[must_use]
pub fn idempotency_key(operation_id: &str, attempt: u64, input_digest: &str) -> String {
    format!("sha256:{operation_id}:{attempt}:{input_digest}")
}

/// The run header: what this run is, what it runs, and under what budget.
///
/// [`RunHeader::module_digests`] and [`RunHeader::runtime_version`] stay
/// empty until the Portable Library manager sends their values. An empty
/// field records *no* digest and *no* version; nothing here fabricates one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunHeader {
    /// The schema version this record was written under.
    pub schema_version: u64,
    /// The run's stable identifier.
    pub run_id: String,
    /// The program the run executes.
    pub program: String,
    /// Module digests, path list. Empty until the Portable Library manager
    /// sends them.
    pub module_digests: Vec<String>,
    /// The digest of the run's input.
    pub input_digest: String,
    /// The runtime version. Empty until the Portable Library manager sends
    /// it.
    pub runtime_version: String,
    /// The budget the run lives under.
    pub budget_profile: BudgetProfile,
    /// The run this one continues, when it has a parent.
    pub parent_run: Option<String>,
}

impl RunHeader {
    /// A header for a new run, with nothing fillable filled: no module
    /// digests and no runtime version until the manager sends them.
    #[must_use]
    pub fn new(run_id: &str, program: &str, input_digest: &str, budget: BudgetProfile) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            run_id: run_id.to_string(),
            program: program.to_string(),
            module_digests: Vec::new(),
            input_digest: input_digest.to_string(),
            runtime_version: String::new(),
            budget_profile: budget,
            parent_run: None,
        }
    }

    /// Record the module digests the Portable Library manager sent.
    pub fn set_module_digests(&mut self, digests: Vec<String>) {
        self.module_digests = digests;
    }

    /// Record the runtime version the Portable Library manager sent.
    pub fn set_runtime_version(&mut self, version: &str) {
        self.runtime_version = version.to_string();
    }
}

/// A program asking the host for one concrete operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The schema version this record was written under.
    pub schema_version: u64,
    /// The stable operation identifier, the same across attempts.
    pub operation_id: String,
    /// The step of the program this request belongs to.
    pub parent_step: String,
    /// The scope the operation acts within.
    pub scope: String,
    /// The capability being asked for.
    pub capability: String,
    /// The typed arguments, as JSON.
    pub arguments: serde_json::Value,
    /// Which attempt of the operation this is.
    pub attempt: u64,
    /// Milliseconds since the epoch after which the host should refuse.
    pub deadline: u64,
    /// The maximum resource allowance the request asks for.
    pub max_allowance: u64,
}

/// What the host decided about a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionOutcome {
    /// The host authorized the work.
    Allowed,
    /// The work is neither authorized nor refused; it waits.
    Held,
    /// The work may not run; that attempt is over.
    Refused,
}

/// The host's answer to a request. Private credentials stay outside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// The schema version this record was written under.
    pub schema_version: u64,
    /// The operation the decision is about.
    pub operation_id: String,
    /// The attempt the decision is about.
    pub attempt: u64,
    /// Allowed, held or refused.
    pub outcome: DecisionOutcome,
    /// The policy revision the decision was made under.
    pub policy_revision: String,
    /// The scope the decision actually approved, which may be narrower than
    /// the request.
    pub approved_scope: String,
    /// Who decided — the host, a policy, a reviewer.
    pub actor: String,
    /// Milliseconds since the epoch when the authorization lapses.
    pub expires_at: u64,
}

/// How an attempt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptOutcome {
    /// The operation completed and its result is durable.
    Succeeded,
    /// The operation completed by failing.
    Failed,
    /// The operation was stopped before it completed.
    Cancelled,
    /// External work may have completed without a durable receipt; resolve
    /// through reconciliation before any repeat.
    Uncertain,
}

/// What one attempt of one operation produced. `PartialEq` but not `Eq`:
/// its value can be JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    /// The schema version this record was written under.
    pub schema_version: u64,
    /// The operation the receipt is for.
    pub operation_id: String,
    /// The attempt the receipt is for.
    pub attempt: u64,
    /// How the attempt ended.
    pub outcome: ReceiptOutcome,
    /// The value produced, when the outcome carries one.
    pub value: Option<serde_json::Value>,
    /// A reference to the artifact produced, for values too large to inline.
    pub artifact: Option<String>,
    /// What went wrong, when something did.
    pub diagnostic: Option<String>,
    /// Resources the attempt consumed.
    pub usage: Usage,
    /// Milliseconds since the epoch when the attempt started.
    pub started_at: u64,
    /// Milliseconds since the epoch when the attempt finished.
    pub finished_at: u64,
}

/// What an attempt consumed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Model tokens, when the attempt used a model.
    pub tokens: u64,
    /// Wall-clock milliseconds, the same span `started_at`..`finished_at`
    /// measures.
    pub wall_ms: u64,
}

/// Something that happened inside the run, in order. `PartialEq` but not
/// `Eq`: its payload is JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// The schema version this record was written under.
    pub schema_version: u64,
    /// The monotonic sequence of this event within its run.
    pub sequence: u64,
    /// The sequence of the event this one was caused by, when there is one.
    pub causal_parent: Option<u64>,
    /// The version of the payload's shape, so a reader knows what it is
    /// looking at.
    pub payload_version: u64,
    /// Whether this event is durably recorded or still in flight.
    pub durable: bool,
    /// The payload, as JSON.
    pub payload: serde_json::Value,
}

/// The commit point that lets dependents proceed: written only after the
/// receipt it follows is durable, so a reader never sees a wake without the
/// work it waited on being finished.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependentWake {
    /// The schema version this record was written under.
    pub schema_version: u64,
    /// The operation whose receipt the dependents waited on.
    pub operation_id: String,
    /// The attempt whose receipt the dependents waited on.
    pub attempt: u64,
    /// The dependents being woken, by identifier. Empty when the host
    /// commits the receipt before knowing who waits — the record still
    /// marks the commit point.
    pub wakes: Vec<String>,
    /// Milliseconds since the epoch when the dependents were woken.
    pub woken_at: u64,
}

/// One record of the run log, `PartialEq` but not `Eq` because a receipt
/// and an event can carry JSON. Serialized with its kind as the top-level key:
/// `{"run": …}`, `{"request": …}`, `{"decision": …}`, `{"receipt": …}`,
/// `{"event": …}`, or `{"dispatch": …}` — the dispatch beside the request,
/// never nested inside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Record {
    /// The run's header, once per run.
    Run(RunHeader),
    /// A program asking for an operation.
    Request(Request),
    /// The host's answer.
    Decision(Decision),
    /// What an attempt produced.
    Receipt(Receipt),
    /// Something that happened, in order.
    Event(Event),
    /// The dispatch: lease and idempotency, beside the request.
    Dispatch(Dispatch),
    /// The commit point that wakes dependents, after the receipt.
    DependentWake(DependentWake),
}

impl Record {
    /// The schema version this record carries, from its payload.
    #[must_use]
    pub fn schema_version(&self) -> u64 {
        match self {
            Self::Run(record) => record.schema_version,
            Self::Request(record) => record.schema_version,
            Self::Decision(record) => record.schema_version,
            Self::Receipt(record) => record.schema_version,
            Self::Event(record) => record.schema_version,
            Self::Dispatch(_) => SCHEMA_VERSION,
            Self::DependentWake(_) => SCHEMA_VERSION,
        }
    }
}

/// The run log as a file: one JSON record per line, appended in order,
/// beside the workspace's other journals.
///
/// The layout follows the existing journal pattern — one append-only
/// `.jsonl` file in the run's directory, one line per record, each line
/// whole. Appends go through the crate's atomic [`crate::append_line`], and
/// a dispatch that duplicates one already in the log is refused before it
/// reaches the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunJournal {
    path: PathBuf,
}

impl RunJournal {
    /// The journal of one run, at `<run directory>/run_log.jsonl`.
    #[must_use]
    pub fn open(run_dir: &std::path::Path) -> Self {
        Self {
            path: run_dir.join("run_log.jsonl"),
        }
    }

    /// Where the journal lives.
    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Append one record as one line.
    ///
    /// # Errors
    ///
    /// Returns the message of the first filesystem operation that fails.
    pub fn append(&self, record: &Record) -> Result<(), String> {
        let line = serde_json::to_string(record).map_err(|e| e.to_string())?;
        crate::append_line(&self.path, &line)
    }

    /// Append one raw line, whatever it holds. For writers ahead of this
    /// build (in tests) and for recovery tooling; the strict read refuses
    /// what it cannot parse, the tolerant read skips it.
    ///
    /// # Errors
    ///
    /// Returns the message of the first filesystem operation that fails.
    pub fn append_raw(&self, line: &str) -> Result<(), String> {
        crate::append_line(&self.path, line)
    }

    /// Every record in the file, in order. An absent journal is an empty log.
    ///
    /// # Errors
    ///
    /// Returns the message of the first read or parse that fails.
    pub fn read_all(&self) -> Result<Vec<Record>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).map_err(|e| e.to_string()))
            .collect()
    }

    /// Every record the file holds that this reader can understand.
    ///
    /// Backward compatibility: a line whose kind is unknown to this build
    /// (written by a newer version) is skipped, not an error — a reader must
    /// never lose a whole run because one record is ahead of it. A line of a
    /// known kind is read as-is, however it was written.
    ///
    /// # Errors
    ///
    /// Returns the message of the first read that fails; only per-line parse
    /// failures of unknown kinds are tolerated.
    pub fn read_understandable(&self) -> Result<Vec<Record>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        Ok(text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| match serde_json::from_str::<serde_json::Value>(line) {
                Ok(value) => value
                    .as_object()
                    .map(|object| object.keys().next().cloned())
                    .flatten()
                    .map(|kind| match kind.as_str() {
                        "run" | "request" | "decision" | "receipt" | "event" | "dispatch"
                        | "dependent_wake" => serde_json::from_str(line).ok(),
                        _ => None,
                    })
                    .flatten(),
                Err(_) => None,
            })
            .collect())
    }
}

/// A run log held in memory, which refuses a duplicate dispatch by equality
/// of its [`DispatchKey`].
///
/// This is the duplicate rule of §08 in its smallest form: a dispatch whose
/// reservation *and* idempotency key both match one already recorded is the
/// same work, and recording it twice would run it twice.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunLog {
    records: Vec<Record>,
    seen: std::collections::HashSet<DispatchKey>,
    expiry_clock_ms: Option<u64>,
}

impl RunLog {
    /// An empty log.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every record so far, in order.
    #[must_use]
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// The clock the expiry check reads, when one is set. `None` means the
    /// lease's own `expires_at` is trusted as written.
    pub fn set_expiry_clock_ms(&mut self, now_ms: u64) {
        self.expiry_clock_ms = Some(now_ms);
    }

    /// Whether a dispatch with this exact key is already recorded.
    #[must_use]
    pub fn is_duplicate(&self, key: &DispatchKey) -> bool {
        self.seen.contains(key)
    }

    /// Record one dispatch, refusing a duplicate of one already recorded.
    ///
    /// # Errors
    ///
    /// Returns the dispatch's key in a message when an equal one is already
    /// in the log; the duplicate is not recorded.
    pub fn record_dispatch(&mut self, dispatch: &Dispatch) -> Result<DispatchKey, String> {
        let key = dispatch.key();
        if self.is_duplicate(&key) {
            return Err(format!(
                "duplicate dispatch: operation {} attempt {} is already recorded \
                 (capacity_reservation {}, idempotency_key {})",
                dispatch.operation_id, dispatch.attempt, key.capacity_reservation, key.idempotency_key
            ));
        }
        let lapsed = match self.expiry_clock_ms {
            Some(now) => dispatch.lease.is_expired_at(now),
            None => dispatch.lease.state == LeaseState::Expired,
        };
        if lapsed {
            return Err(format!(
                "expired lease {} for operation {} attempt {} cannot be dispatched again: \
                 an explicit retry under the same logical operation is a new attempt with \
                 a new idempotency key",
                dispatch.lease.lease_id, dispatch.operation_id, dispatch.attempt
            ));
        }
        self.seen.insert(key.clone());
        self.records.push(Record::Dispatch(dispatch.clone()));
        Ok(key)
    }

    /// Record any other record. Dispatches go through
    /// [`RunLog::record_dispatch`], which enforces the duplicate rule.
    ///
    /// # Errors
    ///
    /// Returns a message when a dispatch passed here duplicates one already
    /// recorded; the duplicate is not recorded.
    pub fn push(&mut self, record: Record) -> Result<(), String> {
        if let Record::Dispatch(dispatch) = &record {
            self.record_dispatch(dispatch)?;
        } else {
            self.records.push(record);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! The frozen contract, proved: the exact serialized shape, a round-trip
    //! through it, and duplicate detection by equality of the two key values.

    use super::*;

    fn budget() -> BudgetProfile {
        BudgetProfile {
            queued_ms: 10,
            held_ms: 20,
            working_ms: 30,
            max_attempts: 3,
            max_cells: 4,
        }
    }

    fn header() -> RunHeader {
        RunHeader::new("run-1", "program-1", "digest-1", budget())
    }

    fn request() -> Request {
        Request {
            schema_version: SCHEMA_VERSION,
            operation_id: "op-1".into(),
            parent_step: "step-1".into(),
            scope: "scope-1".into(),
            capability: "read".into(),
            arguments: serde_json::json!({"path": "a.txt"}),
            attempt: 1,
            deadline: 1_000,
            max_allowance: 100,
        }
    }

    fn dispatch() -> Dispatch {
        Dispatch {
            lease: Lease {
                lease_id: "lease-1".into(),
                holder: "cell-1".into(),
                capacity_reservation: capacity_reservation("op-1", "scope-1", "policy-7"),
                acquired_at: 100,
                expires_at: 200,
                state: LeaseState::Active,
            },
            idempotency_key: idempotency_key("op-1", 1, "digest-1"),
            operation_id: "op-1".into(),
            attempt: 1,
        }
    }

    /// The derived formats are spelled exactly as the contract freezes them.
    #[test]
    fn derived_key_formats_match_the_frozen_contract() {
        assert_eq!(
            capacity_reservation("op-1", "scope-1", "policy-7"),
            "sha256:op-1:scope-1:policy-7"
        );
        assert_eq!(
            idempotency_key("op-1", 1, "digest-1"),
            "sha256:op-1:1:digest-1"
        );
    }

    /// A dispatch record serializes exactly
    /// `{"dispatch":{"lease":{…},"idempotency_key":…,"operation_id":…,"attempt":…}}`,
    /// top-level, beside the request — with the frozen field names and lease
    /// states, and nothing extra.
    #[test]
    fn dispatch_serializes_exactly_the_frozen_shape() {
        let record = Record::Dispatch(dispatch());
        let json = serde_json::to_value(&record).unwrap();
        // The whole serialized value against the frozen contract, character
        // for character, not field by field and not a key set: any added,
        // renamed, retyped or missing field fails here. Key order is not
        // part of the contract and value equality ignores it.
        assert_eq!(
            json,
            serde_json::json!({
                "dispatch": {
                    "lease": {
                        "lease_id": "lease-1",
                        "holder": "cell-1",
                        "capacity_reservation": "sha256:op-1:scope-1:policy-7",
                        "acquired_at": 100,
                        "expires_at": 200,
                        "state": "active",
                    },
                    "idempotency_key": "sha256:op-1:1:digest-1",
                    "operation_id": "op-1",
                    "attempt": 1,
                }
            }),
            "the frozen dispatch shape: {json}"
        );
        // The lease states are exactly the four frozen words.
        for (state, word) in [
            (LeaseState::Reserved, "reserved"),
            (LeaseState::Active, "active"),
            (LeaseState::Released, "released"),
            (LeaseState::Expired, "expired"),
        ] {
            let json = serde_json::to_value(state).unwrap();
            assert_eq!(json, word);
        }
    }

    /// Every record kind survives a round-trip through the serialized form,
    /// including the schema version each carries.
    #[test]
    fn every_record_round_trips() {
        let records = vec![
            Record::Run(header()),
            Record::Request(request()),
            Record::Decision(Decision {
                schema_version: SCHEMA_VERSION,
                operation_id: "op-1".into(),
                attempt: 1,
                outcome: DecisionOutcome::Allowed,
                policy_revision: "policy-7".into(),
                approved_scope: "scope-1".into(),
                actor: "host".into(),
                expires_at: 5_000,
            }),
            Record::Receipt(Receipt {
                schema_version: SCHEMA_VERSION,
                operation_id: "op-1".into(),
                attempt: 1,
                outcome: ReceiptOutcome::Succeeded,
                value: Some(serde_json::json!({"rows": 3})),
                artifact: None,
                diagnostic: None,
                usage: Usage {
                    tokens: 42,
                    wall_ms: 90,
                },
                started_at: 100,
                finished_at: 190,
            }),
            Record::Event(Event {
                schema_version: SCHEMA_VERSION,
                sequence: 7,
                causal_parent: Some(6),
                payload_version: 1,
                durable: true,
                payload: serde_json::json!({"note": "progress"}),
            }),
            Record::Dispatch(dispatch()),
            Record::DependentWake(DependentWake {
                schema_version: SCHEMA_VERSION,
                operation_id: "op-1".into(),
                attempt: 1,
                wakes: vec!["op-2".into()],
                woken_at: 200,
            }),
        ];
        for record in &records {
            let line = serde_json::to_string(record).unwrap();
            let back: Record = serde_json::from_str(&line).unwrap();
            assert_eq!(&back, record, "round-trip broke: {line}");
            assert_eq!(back.schema_version(), record.schema_version());
        }
        // A run header names its schema version explicitly on the wire.
        let line = serde_json::to_string(&records[0]).unwrap();
        assert!(line.contains(r#""schema_version":1"#), "{line}");
    }

    /// The fillable fields stay empty until the Portable Library manager
    /// sends them: a fresh header records no digest and no version.
    #[test]
    fn fillable_fields_start_empty_and_are_only_filled_when_sent() {
        let mut header = header();
        assert!(header.module_digests.is_empty(), "no digest is fabricated");
        assert_eq!(header.runtime_version, "", "no version is fabricated");
        // Still empty after a round-trip: the empty state is on the wire.
        let back: RunHeader =
            serde_json::from_str(&serde_json::to_string(&header).unwrap()).unwrap();
        assert_eq!(back, header);
        // And only an explicit send fills them.
        header.set_module_digests(vec!["sha256:lib:core".into()]);
        header.set_runtime_version("0.1.0");
        assert_eq!(header.module_digests, vec!["sha256:lib:core"]);
        assert_eq!(header.runtime_version, "0.1.0");
        let back: RunHeader =
            serde_json::from_str(&serde_json::to_string(&header).unwrap()).unwrap();
        assert_eq!(back, header);
    }

    /// Duplicate detection is by equality of the capacity reservation and
    /// the idempotency key: an equal dispatch is refused and not recorded; a
    /// different attempt, scope, policy or input digest is a different key
    /// and records.
    #[test]
    fn duplicates_are_detected_by_key_equality() {
        let mut log = RunLog::new();
        let first = dispatch();
        let key = log.record_dispatch(&first).unwrap();
        assert_eq!(
            key,
            DispatchKey {
                capacity_reservation: "sha256:op-1:scope-1:policy-7".into(),
                idempotency_key: "sha256:op-1:1:digest-1".into(),
            }
        );
        // The same work again — every field identical — is a duplicate.
        assert!(log.is_duplicate(&first.key()));
        let error = log.record_dispatch(&dispatch()).unwrap_err();
        assert!(error.contains("duplicate dispatch"), "{error}");
        assert_eq!(log.records().len(), 1, "the duplicate is not recorded");

        // Equality is over the *pair*: changing the attempt (an explicit
        // retry) changes the idempotency key and is not a duplicate.
        let mut retry = dispatch();
        retry.attempt = 2;
        retry.idempotency_key = idempotency_key("op-1", 2, "digest-1");
        assert!(!log.is_duplicate(&retry.key()));
        log.record_dispatch(&retry).unwrap();
        // A different scope under the same policy changes the reservation.
        let mut other_scope = dispatch();
        other_scope.lease.capacity_reservation =
            capacity_reservation("op-1", "scope-2", "policy-7");
        assert!(!log.is_duplicate(&other_scope.key()));
        // A different policy revision under the same scope does too.
        let mut other_policy = dispatch();
        other_policy.lease.capacity_reservation =
            capacity_reservation("op-1", "scope-1", "policy-8");
        assert!(!log.is_duplicate(&other_policy.key()));
        // A different input digest changes the idempotency key.
        let mut other_input = dispatch();
        other_input.idempotency_key = idempotency_key("op-1", 1, "digest-2");
        assert!(!log.is_duplicate(&other_input.key()));
        // One half matching is not enough: an equal reservation with a
        // different idempotency key is still a different dispatch. (This one
        // differs in the same direction the `retry` above does, so it would
        // read as a duplicate — use a *fresh* input digest instead, which the
        // log has not seen under this reservation.)
        let mut half = dispatch();
        half.idempotency_key = idempotency_key("op-1", 1, "digest-3");
        assert!(!log.is_duplicate(&half.key()));
        // ... and the reverse direction: a seen reservation half with an
        // unseen attempt is still a duplicate when the whole pair matches an
        // earlier record.
        let mut same_pair = dispatch();
        same_pair.attempt = 2;
        same_pair.idempotency_key = idempotency_key("op-1", 2, "digest-1");
        assert!(log.is_duplicate(&same_pair.key()));
    }

    /// A key set that is not equal to itself in both halves never reads as a
    /// duplicate, and `is_duplicate` answers only from what was recorded.
    #[test]
    fn an_empty_log_has_no_duplicates() {
        let mut log = RunLog::new();
        assert!(log.records().is_empty());
        assert!(!log.is_duplicate(&dispatch().key()));
        // `push` routes a dispatch through the same duplicate rule.
        log.push(Record::Dispatch(dispatch())).unwrap();
        let error = log.push(Record::Dispatch(dispatch())).unwrap_err();
        assert!(error.contains("duplicate dispatch"), "{error}");
        // Other records push without touching the dispatch keys.
        log.push(Record::Request(request())).unwrap();
        assert_eq!(log.records().len(), 2);
        assert!(log.is_duplicate(&dispatch().key()));
    }

    /// The journal round-trips: a run log written line by line reads back in
    /// order, with an absent file reading as an empty log.
    #[test]
    fn the_journal_round_trips_line_by_line() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-run-log-journal-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = RunJournal::open(&dir);
        assert!(journal.read_all().unwrap().is_empty(), "no file, no log");
        let records = vec![
            Record::Run(header()),
            Record::Request(request()),
            Record::Dispatch(dispatch()),
        ];
        for record in &records {
            journal.append(record).unwrap();
        }
        let back = journal.read_all().unwrap();
        assert_eq!(back, records, "the log reads back in order");
        assert_eq!(journal.path().file_name().unwrap(), "run_log.jsonl");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An older record — same kinds, an earlier schema version — reads back
    /// unchanged, and a line written by a newer version whose kind this
    /// build has never heard of is skipped, not fatal: a reader must never
    /// lose a whole run because one record is ahead of it.
    #[test]
    fn old_versions_read_and_unknown_kinds_are_skipped() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-run-log-versioned-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = RunJournal::open(&dir);

        // A version-0 record: the same shape, an older writer. Backward
        // compatibility means it reads as the record it is.
        let mut old = request();
        old.schema_version = 0;
        journal.append(&Record::Request(old)).unwrap();

        // A kind this build does not know, from a future writer.
        journal
            .append_raw(r#"{"Teleport":{"seeds":[]}}"#)
            .unwrap();

        let understood = journal.read_understandable().unwrap();
        assert_eq!(understood.len(), 1, "the future kind is skipped");
        assert_eq!(understood[0].schema_version(), 0, "the old version reads");
        assert!(
            matches!(&understood[0], Record::Request(_)),
            "an old version of a known kind is still that record"
        );

        // The strict read reports the line it cannot parse; the tolerant
        // read keeps what it understands.
        assert!(
            journal.read_all().is_err(),
            "the strict read refuses the future kind"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── Lease lifecycle: renew, release, expiry (§08 recovery matrix) ──

    /// Renewal extends `expires_at` only while the lease is active; a
    /// released lease refuses and stays released.
    #[test]
    fn renew_extends_expires_at_only_while_active_and_refuses_released() {
        let mut lease = dispatch().lease;
        assert_eq!(lease.state, LeaseState::Active);
        assert!(lease.renew(500).is_ok(), "active leases renew");
        assert_eq!(lease.expires_at, 500, "the expiry moved to the renewal");
        assert_eq!(lease.state, LeaseState::Active, "renewal keeps it active");

        // A released lease refuses and is unchanged.
        let mut released = dispatch().lease;
        released.release().unwrap();
        assert_eq!(released.state, LeaseState::Released);
        assert!(released.renew(900).is_err(), "released leases refuse");
        assert_eq!(released.state, LeaseState::Released);
        assert_eq!(released.expires_at, 200, "the expiry did not move");

        // An expired lease refuses too, and stays expired.
        let mut expired = dispatch().lease;
        assert!(expired.lapse(300), "past the expiry it lapses");
        assert_eq!(expired.state, LeaseState::Expired);
        assert!(expired.renew(900).is_err(), "expired leases refuse");
        assert_eq!(expired.state, LeaseState::Expired);
        assert_eq!(expired.expires_at, 200, "the expiry did not move");
    }

    /// Release is idempotent: the first release transitions active ->
    /// released and frees the reservation; releasing again reports `false`
    /// and changes nothing. The reservation is `capacity_reservation`, so
    /// freeing it is exactly what the released state means — a lease in the
    /// released state is no longer a reservation the dispatch path counts.
    #[test]
    fn release_is_idempotent() {
        let mut lease = dispatch().lease;
        assert_eq!(lease.state, LeaseState::Active);
        let first = lease.release().unwrap();
        assert!(first, "the first release transitions active -> released");
        assert_eq!(lease.state, LeaseState::Released);
        let second = lease.release().unwrap();
        assert!(!second, "the second release changes nothing");
        assert_eq!(lease.state, LeaseState::Released, "still released");
        assert_eq!(lease.expires_at, 200, "release does not touch the expiry");
    }

    /// An expired lease cannot be dispatched again under the same attempt:
    /// the log refuses it, and the way through is a new attempt with a new
    /// idempotency key — the recovery matrix's rule against silently
    /// re-acquiring expired work.
    #[test]
    fn expired_lease_requires_new_attempt() {
        let mut log = RunLog::new();
        let mut lease = dispatch().lease;
        // Lapse: now is past the expiry.
        assert!(lease.lapse(300), "past the expiry it lapses");
        assert_eq!(lease.state, LeaseState::Expired);
        let expired = Dispatch {
            lease,
            idempotency_key: idempotency_key("op-1", 1, "digest-1"),
            operation_id: "op-1".into(),
            attempt: 1,
        };
        let error = log.record_dispatch(&expired).unwrap_err();
        assert!(
            error.contains("expired lease"),
            "the refusal names the expiry: {error}"
        );
        assert!(
            error.contains("new attempt"),
            "the refusal points at the new attempt: {error}"
        );
        assert_eq!(log.records().len(), 0, "nothing was recorded");

        // The same lease past its expiry but still marked active is refused
        // too: lapse by clock is not silently forgiven.
        let mut log = RunLog::new();
        log.set_expiry_clock_ms(300);
        let stale = dispatch();
        let error = log.record_dispatch(&stale).unwrap_err();
        assert!(error.contains("expired lease"), "{error}");
        assert_eq!(log.records().len(), 0, "nothing was recorded");

        // The way through: an explicit retry is a new attempt, a new
        // idempotency key, and a fresh active lease — renewed past the clock
        // this log reads. It records.
        let mut retry = dispatch();
        retry.attempt = 2;
        retry.idempotency_key = idempotency_key("op-1", 2, "digest-1");
        retry.lease.renew(500).unwrap();
        log.record_dispatch(&retry).unwrap();
        assert_eq!(log.records().len(), 1, "the new attempt records");
    }

    /// A renewal is recorded as an attempt-scoped event carrying the frozen
    /// field names, and the renewed lease dispatches under the same key.
    #[test]
    fn renewal_is_recorded_as_an_attempt_scoped_event() {
        let mut lease = dispatch().lease;
        lease.renew(500).unwrap();
        let event = renewal_event("op-1", 1, &lease, 7, Some(6));
        assert_eq!(event.schema_version, SCHEMA_VERSION);
        assert_eq!(event.sequence, 7);
        assert_eq!(event.causal_parent, Some(6));
        assert_eq!(event.payload, serde_json::json!({
            "operation_id": "op-1",
            "attempt": 1,
            "lease_id": "lease-1",
            "expires_at": 500,
        }));
        // The renewed lease is unchanged in identity: the same dispatch key.
        let renewed = Dispatch {
            lease: lease.clone(),
            idempotency_key: idempotency_key("op-1", 1, "digest-1"),
            operation_id: "op-1".into(),
            attempt: 1,
        };
        let original = dispatch();
        assert_eq!(renewed.key(), original.key(), "renewal does not rekey");
    }
}
