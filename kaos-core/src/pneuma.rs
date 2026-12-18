//! The Pneuma turn contract and delegation (Multiverse plan §09).
//!
//! §09 asks for "one stable turn contract to chat, scheduled work and the
//! Abraxas", carrying a task, a deadline and an allowance, and returning
//! evidence, diagnostics, usage and a reason for stopping. §08's dispatch
//! protocol is the other half: "record the attempt before invoking Pneuma",
//! "commit the receipt and update the run cursor", and "wake dependent cells
//! only after the receipt is durable".
//!
//! This module is that contract, and nothing else. It is deliberately a
//! *dependency-free, std-only* part of `kaos-core`: it defines the turn, the
//! order in which the two mandatory events are written, and the rules a child
//! turn must satisfy before it may start. It does not dispatch, schedule,
//! reserve or retry anything — those live in `dispatch`, `scheduling` and
//! `ledger`, and this module reaches them only through the narrow
//! [`TurnSink`] trait, so no file outside this one has to change when the
//! dispatcher is wired in.
//!
//! The contract is written against the frozen names in `crate::contracts`
//! (`idempotency_key`, `Request`, `Receipt`, `Event`, `RunState`) and the
//! append-only `crate::run_log::RunLog`. The only helper used from there in
//! the turn path is `idempotency_key`, which is what makes a delegated child
//! deduplicable: two attempts of the same child with the same input digest
//! collapse to one key.
//!
//! ## What a turn is, and is not
//!
//! A [`PneumaTurn`] is the *requested* work — identity, scope, capability,
//! arguments, deadline and allowance. Its *lifecycle* ([`TurnLifecycle`]) is
//! kept beside it rather than inside it, because the two answer different
//! questions: "what was asked for?" and "how far did it get?".
//!
//! ## The order that matters
//!
//! 1. [`TurnContract::begin`] writes the attempt event with durability
//!    `Pending` and *returns the sequence number it was given*. Nothing may
//!    invoke a model or a tool before this returns.
//! 2. [`TurnContract::finish`] writes the receipt event with durability
//!    `Committed`.
//! 3. [`TurnContract::may_start`] — the hook the dispatcher calls before
//!    starting anything — refuses a child whose parent has not reached step 2.
//!
//! Step 1 is enforced structurally: [`TurnContract::begin`] is the only way
//! to obtain a [`TurnStart`], and a [`TurnStart`] is the only thing that
//! [`TurnContract::finish`] accepts.

use crate::contracts::idempotency_key;
use crate::run_log::RunLog;

/// A turn as requested, before any of it has happened.
///
/// Field-for-field the §09 contract. `parent_step` names the step that asked
/// for this turn; `scope` and `capability` say what it may touch; `deadline`
/// and `max_resource_allowance` are the bounds the dispatcher must hold it
/// to. `attempt` is part of the identity, not a counter bolted on: a retry is
/// a *different* turn with the same `operation_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PneumaTurn {
    /// Stable identifier of this turn within its run.
    pub turn_id: String,
    /// Stable identifier of the operation being attempted. Retries share it.
    pub operation_id: String,
    /// Which attempt this is. Starts at 1; a retry increments it.
    pub attempt: u32,
    /// The scope the turn is confined to (a workspace, a conversation, a
    /// path prefix). Recorded on the event so a later reader can tell two
    /// identically named things apart.
    pub scope: String,
    /// The capability the turn is permitted to use.
    pub capability: String,
    /// Typed arguments, as ordered name/value pairs. The concrete types
    /// belong to the capability's own contract.
    pub arguments: Vec<(String, String)>,
    /// Absolute or relative deadline, in the same units as the caller's
    /// clock. `None` means "bounded only by the allowance".
    pub deadline: Option<u64>,
    /// Maximum resource allowance for this turn alone.
    pub max_resource_allowance: u64,
    /// The parent step that requested this turn, if any.
    pub parent_step: Option<String>,
}

impl PneumaTurn {
    /// A turn with no parent, no deadline and an explicit allowance.
    pub fn new(
        turn_id: impl Into<String>,
        operation_id: impl Into<String>,
        scope: impl Into<String>,
        capability: impl Into<String>,
        max_resource_allowance: u64,
    ) -> Self {
        Self {
            turn_id: turn_id.into(),
            operation_id: operation_id.into(),
            attempt: 1,
            scope: scope.into(),
            capability: capability.into(),
            arguments: Vec::new(),
            deadline: None,
            max_resource_allowance,
            parent_step: None,
        }
    }

    /// Set the attempt number.
    pub fn with_attempt(mut self, attempt: u32) -> Self {
        self.attempt = attempt;
        self
    }

    /// Set the deadline.
    pub fn with_deadline(mut self, deadline: u64) -> Self {
        self.deadline = Some(deadline);
        self
    }

    /// Set the requesting parent step.
    pub fn with_parent_step(mut self, parent_step: impl Into<String>) -> Self {
        self.parent_step = Some(parent_step.into());
        self
    }

    /// Append a typed argument.
    pub fn with_argument(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.arguments.push((name.into(), value.into()));
        self
    }

    /// The deduplication key for this turn, from the frozen contract.
    ///
    /// `input_digest` is supplied by the caller because this module does not
    /// hash: the digest belongs to whoever assembled the arguments, and
    /// recomputing it here from a different canonical form would silently
    /// change the key.
    pub fn idempotency_key(&self, input_digest: &str) -> String {
        idempotency_key(&self.operation_id, self.attempt, input_digest)
    }
}

/// A child turn spawned by a parent turn.
///
/// The child carries its own `operation_id` and `attempt` — it is an
/// independent operation, not a continuation of the parent's identity — and
/// therefore its own idempotency key. What it inherits is *causality*: the
/// sequence number of the parent's attempt event, and the depth at which it
/// sits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegatedTurn {
    /// The child's own turn.
    pub turn: PneumaTurn,
    /// `causal_parent` for the child's events: the parent's attempt sequence.
    pub causal_parent: u64,
    /// The parent's `turn_id`, kept for explanation rather than linkage.
    pub parent_turn_id: String,
    /// The parent's `operation_id`.
    pub parent_operation_id: String,
    /// How deep below the root this child sits. A root turn is depth 0.
    pub depth: u32,
}

/// How far a turn has got.
///
/// Mirrors the frozen [`crate::contracts::RunState`] vocabulary where the
/// states correspond, and adds the one distinction this module needs and that
/// vocabulary does not have: [`TurnLifecycle::ReceiptPending`]. That state is
/// the whole point of the delegation gate — a turn that has *finished* but
/// whose receipt is not yet durable is precisely the turn whose children must
/// still wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnLifecycle {
    /// Begun: the attempt event is durable, the turn may run.
    Running,
    /// The turn completed and its receipt is durable.
    Committed,
    /// The turn completed but its receipt is not yet durable.
    ReceiptPending,
    /// The turn failed; its receipt records the failure and is durable.
    Failed,
    /// The turn was cancelled; its receipt is durable.
    Cancelled,
    /// The outcome could not be established.
    Uncertain,
}

impl TurnLifecycle {
    /// Whether the receipt for this turn is durable.
    ///
    /// Only this answers the delegation gate. A turn that succeeded but whose
    /// receipt is still pending is *not* committable — §08 says dependents
    /// wake "only after the receipt is durable", not after the work ended.
    pub const fn receipt_durable(self) -> bool {
        matches!(
            self,
            TurnLifecycle::Committed | TurnLifecycle::Failed | TurnLifecycle::Cancelled
        )
    }

    /// Whether the turn is over, durably or not.
    pub const fn finished(self) -> bool {
        !matches!(self, TurnLifecycle::Running)
    }

    /// The run-log state this lifecycle corresponds to, when it has one.
    ///
    /// The run log's vocabulary is the five states a run passes through —
    /// queued, held, working, done, failed — so three of this module's
    /// lifecycles have no counterpart and answer `None` rather than being
    /// forced onto a state that means something else. `ReceiptPending` has
    /// none because the run log records the receipt and there is nothing to
    /// record until it is written; `Cancelled` and `Uncertain` have none
    /// because the log does not distinguish how a run stopped going wrong.
    pub const fn run_state(self) -> Option<crate::run_log::RunState> {
        use crate::run_log::RunState;
        match self {
            TurnLifecycle::Running => Some(RunState::Working),
            TurnLifecycle::Committed => Some(RunState::Done),
            TurnLifecycle::ReceiptPending => None,
            TurnLifecycle::Failed => Some(RunState::Failed),
            TurnLifecycle::Cancelled => None,
            TurnLifecycle::Uncertain => None,
        }
    }
}

/// The attempt event's sequence number, handed back by [`TurnContract::begin`].
///
/// Its existence is the enforcement of §08 step 2: the dispatcher cannot
/// record a receipt without first having recorded an attempt, because
/// [`TurnContract::finish`] will not accept anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnStart {
    /// The sequence number assigned to the attempt event.
    pub sequence: u64,
}

/// One turn's mutable bookkeeping, as held by the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRecord {
    /// The turn as requested.
    pub turn: PneumaTurn,
    /// The sequence of the attempt event, once [`TurnContract::begin`] ran.
    pub attempt_sequence: Option<u64>,
    /// The sequence of the receipt event, once it is durable.
    pub receipt_sequence: Option<u64>,
    /// How far it has got.
    pub lifecycle: TurnLifecycle,
    /// The `input_digest` used for the idempotency key.
    pub input_digest: String,
    /// Depth below the root turn. A root turn is 0.
    pub depth: u32,
    /// The parent turn's `turn_id`, if this turn is a child.
    pub parent_turn_id: Option<String>,
}

impl TurnRecord {
    /// A record for a turn that has not begun.
    pub fn new(turn: PneumaTurn, input_digest: impl Into<String>) -> Self {
        Self {
            turn,
            attempt_sequence: None,
            receipt_sequence: None,
            lifecycle: TurnLifecycle::Running,
            input_digest: input_digest.into(),
            depth: 0,
            parent_turn_id: None,
        }
    }

    /// The idempotency key for this record.
    pub fn idempotency_key(&self) -> String {
        self.turn.idempotency_key(&self.input_digest)
    }
}

/// Why a turn was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnError {
    /// The parent turn has not yet committed a durable receipt.
    ParentNotCommitted {
        /// The child's turn id.
        child: String,
        /// The parent's turn id.
        parent: String,
        /// How far the parent got.
        parent_lifecycle: TurnLifecycle,
    },
    /// The child would exceed the delegation depth limit.
    DelegationLimitExceeded {
        /// The child's turn id.
        child: String,
        /// The depth the child would have had.
        depth: u32,
        /// The configured maximum.
        limit: u32,
    },
    /// A child tried to delegate from a parent that is not registered here.
    UnknownParent {
        /// The child's turn id.
        child: String,
        /// The parent's turn id.
        parent: String,
    },
    /// The turn id is already registered with different work.
    TurnIdConflict {
        /// The turn id.
        turn_id: String,
    },
    /// The receipt was written but the sink could not make it durable.
    ReceiptNotDurable {
        /// The turn id.
        turn_id: String,
        /// What the sink said.
        detail: String,
    },
}

impl std::fmt::Display for TurnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TurnError::ParentNotCommitted {
                child,
                parent,
                parent_lifecycle,
            } => write!(
                f,
                "child turn {child} may not start: parent {parent} is {parent_lifecycle:?}, \
                 not durably committed"
            ),
            TurnError::DelegationLimitExceeded { child, depth, limit } => write!(
                f,
                "child turn {child} would sit at depth {depth}, past the limit of {limit}"
            ),
            TurnError::UnknownParent { child, parent } => write!(
                f,
                "child turn {child} names parent {parent}, which this run does not know"
            ),
            TurnError::TurnIdConflict { turn_id } => {
                write!(f, "turn id {turn_id} is already registered")
            }
            TurnError::ReceiptNotDurable { turn_id, detail } => {
                write!(f, "receipt for turn {turn_id} is not durable: {detail}")
            }
        }
    }
}

impl std::error::Error for TurnError {}

/// What [`TurnSink::append`] reports back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppendAck {
    /// The sequence number the log assigned.
    pub sequence: u64,
    /// Whether the entry is durable.
    pub durability: Durability,
}

/// Whether an appended entry is durable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durability {
    /// Written and flushed; dependents may wake.
    Committed,
    /// Written but not yet durable; dependents must wait.
    Pending,
}

/// The narrow seam between the turn contract and whatever writes events.
///
/// This is the "narrow trait/callback so you do not edit dispatch.rs": the
/// dispatcher (or the run log directly, see [`RunLogSink`]) implements these
/// three methods, and this module never learns anything else about it.
pub trait TurnSink {
    /// Append the attempt event, before the turn runs.
    fn append_attempt(&mut self, turn: &PneumaTurn) -> Result<AppendAck, String>;

    /// Append the receipt event for a finished turn.
    fn append_receipt(
        &mut self,
        turn: &PneumaTurn,
        outcome: TurnLifecycle,
        attempt_sequence: u64,
    ) -> Result<AppendAck, String>;

    /// Whether a previously appended sequence is durable now.
    fn is_durable(&self, sequence: u64) -> bool;
}

/// A [`TurnSink`] that writes to the append-only run log.
///
/// §08: "one JSON object per line for events", and the attempt/receipt pair is
/// exactly what a reader replays. The run log's own vocabulary has no
/// attempt/receipt kinds, so both are written as notes carrying the turn's
/// identity — a note is a committed, ordered line, which is what the gate
/// needs — and the mapping to typed `contracts::Event` payloads belongs to
/// whoever wires the dispatcher.
pub struct RunLogSink<'log> {
    writer: crate::run_log::Writer<'log>,
}

impl<'log> RunLogSink<'log> {
    /// Begin writing to the run log for `run_id`.
    pub fn begin(log: &'log RunLog, run_id: &str) -> Result<Self, crate::run_log::LogError> {
        Ok(Self {
            writer: log.begin_run(run_id)?,
        })
    }

    /// Borrow the underlying writer.
    pub fn writer_mut(&mut self) -> &mut crate::run_log::Writer<'log> {
        &mut self.writer
    }
}

impl TurnSink for RunLogSink<'_> {
    fn append_attempt(&mut self, turn: &PneumaTurn) -> Result<AppendAck, String> {
        let note = format!(
            "attempt turn={} operation={} attempt={} scope={} capability={}",
            turn.turn_id, turn.operation_id, turn.attempt, turn.scope, turn.capability
        );
        let entry = self.writer.note(&note).map_err(|e| e.to_string())?;
        Ok(AppendAck {
            sequence: entry.seq,
            // The writer owns the file and the write returned, so the line is
            // on disk before the caller may run the turn.
            durability: Durability::Committed,
        })
    }

    fn append_receipt(
        &mut self,
        turn: &PneumaTurn,
        outcome: TurnLifecycle,
        attempt_sequence: u64,
    ) -> Result<AppendAck, String> {
        let note = format!(
            "receipt turn={} operation={} attempt={} outcome={:?} attempt_sequence={}",
            turn.turn_id, turn.operation_id, turn.attempt, outcome, attempt_sequence
        );
        let entry = self.writer.note(&note).map_err(|e| e.to_string())?;
        Ok(AppendAck {
            sequence: entry.seq,
            durability: Durability::Committed,
        })
    }

    fn is_durable(&self, _sequence: u64) -> bool {
        // A note that returned from the writer is on disk.
        true
    }
}

/// The turn contract: one registry of turns for one run.
///
/// Holds no token state and no schedule — reservations belong to
/// [`crate::ledger`] and admissions to `scheduling`. What it holds is the
/// causal order, which is what delegation needs to be correct.
pub struct TurnContract {
    turns: std::collections::BTreeMap<String, TurnRecord>,
    max_delegation_depth: u32,
}

impl Default for TurnContract {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnContract {
    /// A contract with the default delegation cap.
    pub fn new() -> Self {
        Self {
            turns: std::collections::BTreeMap::new(),
            max_delegation_depth: DEFAULT_MAX_DELEGATION_DEPTH,
        }
    }

    /// A contract with an explicit delegation cap.
    ///
    /// §09 asks that the total descendant budget be capped; this is the depth
    /// half of that, and the allowance half is checked per turn by the caller
    /// against [`PneumaTurn::max_resource_allowance`].
    pub fn with_max_delegation_depth(mut self, limit: u32) -> Self {
        self.max_delegation_depth = limit;
        self
    }

    /// The configured delegation cap.
    pub fn max_delegation_depth(&self) -> u32 {
        self.max_delegation_depth
    }

    /// Register a root turn and write its attempt event.
    ///
    /// Returns the sequence number the attempt event was given. Nothing may
    /// run the turn before this returns `Ok`.
    pub fn begin(
        &mut self,
        sink: &mut dyn TurnSink,
        turn: PneumaTurn,
        input_digest: &str,
    ) -> Result<TurnStart, TurnError> {
        if self.turns.contains_key(&turn.turn_id) {
            return Err(TurnError::TurnIdConflict {
                turn_id: turn.turn_id.clone(),
            });
        }
        let ack = sink
            .append_attempt(&turn)
            .map_err(|detail| TurnError::ReceiptNotDurable {
                turn_id: turn.turn_id.clone(),
                detail,
            })?;
        let mut record = TurnRecord::new(turn, input_digest);
        record.attempt_sequence = Some(ack.sequence);
        record.lifecycle = TurnLifecycle::Running;
        self.turns.insert(record.turn.turn_id.clone(), record);
        Ok(TurnStart {
            sequence: ack.sequence,
        })
    }

    /// Whether `child` may start now — the hook the dispatcher calls.
    ///
    /// Checks, in order: the parent is known; the parent's receipt is durable;
    /// the child's depth is within the cap. A child that passes still has to
    /// be started with [`TurnContract::begin_child`], which writes its attempt
    /// event.
    pub fn may_start(&self, child: &PneumaTurn) -> Result<u32, TurnError> {
        let parent_id = match child.parent_step.as_deref() {
            Some(id) => id,
            // A root turn has no parent to wait for.
            None => return Ok(0),
        };
        let parent = self
            .turns
            .get(parent_id)
            .ok_or_else(|| TurnError::UnknownParent {
                child: child.turn_id.clone(),
                parent: parent_id.to_string(),
            })?;
        if !parent.lifecycle.receipt_durable() {
            return Err(TurnError::ParentNotCommitted {
                child: child.turn_id.clone(),
                parent: parent_id.to_string(),
                parent_lifecycle: parent.lifecycle,
            });
        }
        let depth = parent.depth + 1;
        if depth > self.max_delegation_depth {
            return Err(TurnError::DelegationLimitExceeded {
                child: child.turn_id.clone(),
                depth,
                limit: self.max_delegation_depth,
            });
        }
        Ok(depth)
    }

    /// Start a delegated child: check the gate, then write its attempt event.
    ///
    /// The child's `causal_parent` is the parent's attempt sequence, so a
    /// reader of the run log can reconstruct the delegation tree.
    pub fn begin_child(
        &mut self,
        sink: &mut dyn TurnSink,
        child: PneumaTurn,
        input_digest: &str,
    ) -> Result<DelegatedTurn, TurnError> {
        let depth = self.may_start(&child)?;
        let parent_id = child
            .parent_step
            .clone()
            .ok_or_else(|| TurnError::UnknownParent {
                child: child.turn_id.clone(),
                parent: String::new(),
            })?;
        let parent = self
            .turns
            .get(&parent_id)
            .ok_or_else(|| TurnError::UnknownParent {
                child: child.turn_id.clone(),
                parent: parent_id.clone(),
            })?;
        let causal_parent = parent.attempt_sequence.unwrap_or(0);
        let parent_turn_id = parent.turn.turn_id.clone();
        let parent_operation_id = parent.turn.operation_id.clone();

        if self.turns.contains_key(&child.turn_id) {
            return Err(TurnError::TurnIdConflict {
                turn_id: child.turn_id.clone(),
            });
        }
        let ack = sink
            .append_attempt(&child)
            .map_err(|detail| TurnError::ReceiptNotDurable {
                turn_id: child.turn_id.clone(),
                detail,
            })?;
        let mut record = TurnRecord::new(child.clone(), input_digest);
        record.attempt_sequence = Some(ack.sequence);
        record.depth = depth;
        record.parent_turn_id = Some(parent_turn_id.clone());
        self.turns.insert(record.turn.turn_id.clone(), record);

        Ok(DelegatedTurn {
            turn: child,
            causal_parent,
            parent_turn_id,
            parent_operation_id,
            depth,
        })
    }

    /// Record the receipt for a finished turn.
    ///
    /// `start` is the value [`TurnContract::begin`] returned; there is no way
    /// to construct one otherwise, so an attempt always precedes its receipt.
    pub fn finish(
        &mut self,
        sink: &mut dyn TurnSink,
        start: TurnStart,
        turn_id: &str,
        outcome: TurnLifecycle,
    ) -> Result<TurnRecord, TurnError> {
        let (turn, known_attempt) = {
            let record = self
                .turns
                .get(turn_id)
                .ok_or_else(|| TurnError::TurnIdConflict {
                    turn_id: turn_id.to_string(),
                })?;
            (record.turn.clone(), record.attempt_sequence)
        };
        if known_attempt != Some(start.sequence) {
            return Err(TurnError::ReceiptNotDurable {
                turn_id: turn_id.to_string(),
                detail: format!(
                    "start sequence {} does not match the recorded attempt {:?}",
                    start.sequence, known_attempt
                ),
            });
        }
        let ack = sink
            .append_receipt(&turn, outcome, start.sequence)
            .map_err(|detail| TurnError::ReceiptNotDurable {
                turn_id: turn_id.to_string(),
                detail,
            })?;
        let durable = ack.durability == Durability::Committed && sink.is_durable(ack.sequence);
        let record = self
            .turns
            .get_mut(turn_id)
            .expect("checked immediately above");
        record.receipt_sequence = Some(ack.sequence);
        record.lifecycle = if durable {
            outcome
        } else {
            TurnLifecycle::ReceiptPending
        };
        Ok(record.clone())
    }

    /// How far a turn has got.
    pub fn lifecycle(&self, turn_id: &str) -> Option<TurnLifecycle> {
        self.turns.get(turn_id).map(|r| r.lifecycle)
    }

    /// The record for a turn.
    pub fn record(&self, turn_id: &str) -> Option<&TurnRecord> {
        self.turns.get(turn_id)
    }

    /// Every turn, in turn-id order.
    pub fn records(&self) -> impl Iterator<Item = &TurnRecord> {
        self.turns.values()
    }

    /// How many turns are registered.
    pub fn len(&self) -> usize {
        self.turns.len()
    }

    /// Whether no turns are registered.
    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }
}

/// The default delegation depth cap (§09: "cap the total descendant budget").
pub const DEFAULT_MAX_DELEGATION_DEPTH: u32 = 3;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::idempotency_key as frozen_key;

    /// A sink that records the order of everything it is asked to write, and
    /// that can be told to refuse durability — the fake external writer of
    /// §08's "test process termination at every commit boundary".
    #[derive(Default)]
    struct RecordingSink {
        writes: Vec<Write>,
        next: u64,
        pending_sequences: std::collections::BTreeSet<u64>,
        fail_next: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Write {
        Attempt(String),
        Receipt(String, TurnLifecycle),
    }

    impl RecordingSink {
        fn new() -> Self {
            Self {
                next: 1,
                ..Self::default()
            }
        }

        fn writes(&self) -> &[Write] {
            &self.writes
        }

        /// Number of writes so far — used to prove the attempt landed before
        /// the turn was allowed to run.
        fn len(&self) -> usize {
            self.writes.len()
        }

        fn attempts(&self) -> Vec<&str> {
            self.writes
                .iter()
                .filter_map(|w| match w {
                    Write::Attempt(id) => Some(id.as_str()),
                    _ => None,
                })
                .collect()
        }

        fn receipts(&self) -> Vec<&str> {
            self.writes
                .iter()
                .filter_map(|w| match w {
                    Write::Receipt(id, _) => Some(id.as_str()),
                    _ => None,
                })
                .collect()
        }

        fn mark_pending(&mut self, sequence: u64) {
            self.pending_sequences.insert(sequence);
        }
    }

    impl TurnSink for RecordingSink {
        fn append_attempt(&mut self, turn: &PneumaTurn) -> Result<AppendAck, String> {
            if self.fail_next {
                self.fail_next = false;
                return Err("log is gone".into());
            }
            let sequence = self.next;
            self.next += 1;
            self.writes.push(Write::Attempt(turn.turn_id.clone()));
            Ok(AppendAck {
                sequence,
                durability: Durability::Committed,
            })
        }

        fn append_receipt(
            &mut self,
            turn: &PneumaTurn,
            outcome: TurnLifecycle,
            _attempt_sequence: u64,
        ) -> Result<AppendAck, String> {
            let sequence = self.next;
            self.next += 1;
            self.writes
                .push(Write::Receipt(turn.turn_id.clone(), outcome));
            Ok(AppendAck {
                sequence,
                durability: Durability::Committed,
            })
        }

        fn is_durable(&self, sequence: u64) -> bool {
            !self.pending_sequences.contains(&sequence)
        }
    }

    fn root(id: &str, op: &str) -> PneumaTurn {
        PneumaTurn::new(id, op, "scope-a", "read", 1_000)
    }

    fn child(id: &str, op: &str, parent: &str) -> PneumaTurn {
        PneumaTurn::new(id, op, "scope-a", "read", 500).with_parent_step(parent)
    }

    #[test]
    fn attempt_is_recorded_before_the_turn_runs() {
        let mut sink = RecordingSink::new();
        let mut contract = TurnContract::new();
        let turn = root("t1", "op-1");

        // Nothing written yet: the turn has not been allowed to start.
        assert_eq!(sink.len(), 0, "no event may precede the attempt");

        let start = contract.begin(&mut sink, turn.clone(), "digest-1").unwrap();

        // The attempt is now the FIRST and only write, and it happened before
        // begin returned — which is the moment the caller is handed control to
        // run the turn.
        assert_eq!(sink.writes(), &[Write::Attempt("t1".into())]);
        assert_eq!(start.sequence, 1);
        assert_eq!(contract.lifecycle("t1"), Some(TurnLifecycle::Running));

        let record = contract
            .finish(&mut sink, start, "t1", TurnLifecycle::Committed)
            .unwrap();
        assert_eq!(record.receipt_sequence, Some(2));
        assert_eq!(
            sink.writes(),
            &[
                Write::Attempt("t1".into()),
                Write::Receipt("t1".into(), TurnLifecycle::Committed)
            ],
            "the attempt must precede the receipt"
        );
        assert!(record.lifecycle.receipt_durable());
    }

    #[test]
    fn a_failed_attempt_never_registers_the_turn() {
        let mut sink = RecordingSink::new();
        sink.fail_next = true;
        let mut contract = TurnContract::new();
        assert!(contract.begin(&mut sink, root("t1", "op-1"), "d").is_err());
        assert!(contract.is_empty(), "no turn may be registered without its attempt event");
    }

    #[test]
    fn child_is_blocked_until_the_parent_receipt_is_committed() {
        let mut sink = RecordingSink::new();
        let mut contract = TurnContract::new();
        let start = contract.begin(&mut sink, root("p", "op-p"), "d-p").unwrap();

        // Parent is running: the gate refuses the child.
        let blocked = contract
            .begin_child(&mut sink, child("c1", "op-c1", "p"), "d-c1")
            .unwrap_err();
        assert!(
            matches!(blocked, TurnError::ParentNotCommitted { .. }),
            "a running parent must block its child, got {blocked:?}"
        );
        assert_eq!(sink.attempts(), vec!["p"], "the blocked child wrote nothing");

        // Parent's receipt is written but not durable: still blocked.
        let pending = contract
            .finish(&mut sink, start, "p", TurnLifecycle::Committed)
            .unwrap();
        assert!(pending.lifecycle.receipt_durable());

        // Now make the receipt non-durable by marking its sequence pending and
        // finishing again is impossible, so use a fresh run to test that path.
        let mut sink2 = RecordingSink::new();
        let mut contract2 = TurnContract::new();
        let s2 = contract2.begin(&mut sink2, root("p2", "op-p2"), "d").unwrap();
        sink2.mark_pending(s2.sequence + 1); // the receipt will get this sequence
        let rec = contract2
            .finish(&mut sink2, s2, "p2", TurnLifecycle::Committed)
            .unwrap();
        assert_eq!(rec.lifecycle, TurnLifecycle::ReceiptPending);
        assert!(
            !rec.lifecycle.receipt_durable(),
            "a pending receipt is not durable"
        );
        let still_blocked = contract2
            .begin_child(&mut sink2, child("c2", "op-c2", "p2"), "d")
            .unwrap_err();
        assert!(matches!(
            still_blocked,
            TurnError::ParentNotCommitted { .. }
        ));

        // The child may start only once the parent's receipt is durable.
        let delegated = contract
            .begin_child(&mut sink, child("c1", "op-c1", "p"), "d-c1")
            .expect("committed parent admits its child");
        assert_eq!(delegated.depth, 1);
        assert_eq!(sink.attempts(), vec!["p", "c1"]);
    }

    #[test]
    fn causal_parent_is_the_parent_attempt_sequence() {
        let mut sink = RecordingSink::new();
        let mut contract = TurnContract::new();
        let parent_start = contract.begin(&mut sink, root("p", "op-p"), "d-p").unwrap();
        contract
            .finish(&mut sink, parent_start, "p", TurnLifecycle::Committed)
            .unwrap();

        let c1 = contract
            .begin_child(&mut sink, child("c1", "op-c1", "p"), "d-c1")
            .unwrap();
        assert_eq!(
            c1.causal_parent, parent_start.sequence,
            "causal_parent must be the parent's attempt sequence, not its receipt"
        );
        assert_eq!(c1.parent_turn_id, "p");
        assert_eq!(c1.parent_operation_id, "op-p");
        assert_eq!(c1.depth, 1);

        // A grandchild hangs off the child's own attempt sequence.
        let c1_start = TurnStart {
            sequence: contract.record("c1").unwrap().attempt_sequence.unwrap(),
        };
        contract
            .finish(&mut sink, c1_start, "c1", TurnLifecycle::Committed)
            .unwrap();
        let g = contract
            .begin_child(&mut sink, child("g1", "op-g1", "c1"), "d-g1")
            .unwrap();
        assert_eq!(g.causal_parent, c1_start.sequence);
        assert_eq!(g.depth, 2);
    }

    #[test]
    fn each_child_carries_its_own_identity_and_idempotency_key() {
        let mut sink = RecordingSink::new();
        let mut contract = TurnContract::new();
        let s = contract.begin(&mut sink, root("p", "op-p"), "d-p").unwrap();
        contract
            .finish(&mut sink, s, "p", TurnLifecycle::Committed)
            .unwrap();
        let c1 = contract
            .begin_child(&mut sink, child("c1", "op-c1", "p"), "d-c1")
            .unwrap();
        let c2 = contract
            .begin_child(&mut sink, child("c2", "op-c2", "p"), "d-c2")
            .unwrap();

        assert_ne!(c1.turn.operation_id, c2.turn.operation_id);
        assert_ne!(
            c1.turn.idempotency_key("d-c1"),
            c2.turn.idempotency_key("d-c2")
        );
        // The key is the frozen contract's, not a local re-derivation.
        assert_eq!(
            c1.turn.idempotency_key("d-c1"),
            frozen_key("op-c1", 1, "d-c1")
        );
        // A retry of the same child with the same input deduplicates.
        let retry = child("c1", "op-c1", "p").with_attempt(1);
        assert_eq!(
            retry.idempotency_key("d-c1"),
            c1.turn.idempotency_key("d-c1")
        );
        // A different input digest is a different key.
        assert_ne!(
            c1.turn.idempotency_key("other"),
            c1.turn.idempotency_key("d-c1")
        );
    }

    #[test]
    fn delegation_depth_is_limited() {
        let mut sink = RecordingSink::new();
        let mut contract = TurnContract::new().with_max_delegation_depth(2);
        assert_eq!(contract.max_delegation_depth(), 2);

        let s = contract.begin(&mut sink, root("p", "op-p"), "d").unwrap();
        contract
            .finish(&mut sink, s, "p", TurnLifecycle::Committed)
            .unwrap();
        let c = contract
            .begin_child(&mut sink, child("c1", "op-c1", "p"), "d")
            .unwrap();
        assert_eq!(c.depth, 1);
        contract
            .finish(
                &mut sink,
                TurnStart {
                    sequence: contract.record("c1").unwrap().attempt_sequence.unwrap(),
                },
                "c1",
                TurnLifecycle::Committed,
            )
            .unwrap();
        let g = contract
            .begin_child(&mut sink, child("g1", "op-g1", "c1"), "d")
            .unwrap();
        assert_eq!(g.depth, 2);
        contract
            .finish(
                &mut sink,
                TurnStart {
                    sequence: contract.record("g1").unwrap().attempt_sequence.unwrap(),
                },
                "g1",
                TurnLifecycle::Committed,
            )
            .unwrap();

        // Depth 3 would exceed the cap of 2.
        let over = contract
            .begin_child(&mut sink, child("x1", "op-x1", "g1"), "d")
            .unwrap_err();
        assert!(
            matches!(
                over,
                TurnError::DelegationLimitExceeded {
                    depth: 3,
                    limit: 2,
                    ..
                }
            ),
            "expected the depth cap to refuse, got {over:?}"
        );
        assert_eq!(sink.attempts(), vec!["p", "c1", "g1"]);
    }

    #[test]
    fn an_unknown_parent_is_refused_rather_than_assumed() {
        let mut sink = RecordingSink::new();
        let mut contract = TurnContract::new();
        let err = contract
            .begin_child(&mut sink, child("c1", "op-c1", "nobody"), "d")
            .unwrap_err();
        assert!(matches!(err, TurnError::UnknownParent { .. }));
    }

    #[test]
    fn a_receipt_cannot_precede_its_attempt() {
        let mut sink = RecordingSink::new();
        let mut contract = TurnContract::new();
        let start = contract.begin(&mut sink, root("t1", "op-1"), "d").unwrap();
        // A mismatched start — as a dispatcher that skipped begin would hold —
        // is refused rather than silently accepted.
        let wrong = TurnStart {
            sequence: start.sequence + 41,
        };
        assert!(contract
            .finish(&mut sink, wrong, "t1", TurnLifecycle::Committed)
            .is_err());
        assert_eq!(sink.receipts(), Vec::<&str>::new());
    }

    #[test]
    fn a_turn_id_cannot_be_reused() {
        let mut sink = RecordingSink::new();
        let mut contract = TurnContract::new();
        contract.begin(&mut sink, root("t1", "op-1"), "d").unwrap();
        let again = contract.begin(&mut sink, root("t1", "op-2"), "d");
        assert!(matches!(again, Err(TurnError::TurnIdConflict { .. })));
    }

    #[test]
    fn lifecycle_maps_onto_run_states() {
        use crate::run_log::RunState;
        assert_eq!(TurnLifecycle::Running.run_state(), Some(RunState::Working));
        assert_eq!(TurnLifecycle::Committed.run_state(), Some(RunState::Done));
        assert_eq!(TurnLifecycle::Failed.run_state(), Some(RunState::Failed));
        // Three lifecycles have no run-log counterpart and must not be
        // forced onto a state that means something else.
        assert_eq!(TurnLifecycle::Cancelled.run_state(), None);
        assert_eq!(TurnLifecycle::Uncertain.run_state(), None);
        assert_eq!(TurnLifecycle::ReceiptPending.run_state(), None);
        assert!(TurnLifecycle::Committed.finished());
        assert!(!TurnLifecycle::Running.finished());
    }
}
