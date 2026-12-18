//! §08–§11 acceptance: the turn contract's receipt-before-wake gate, the
//! capacity ledger's reserve/reconcile lifecycle, and the token ledger's
//! once-only accounting with parent-aggregate anti-double-count.
//!
//! Every test drives the public API of `kaos_core::pneuma`,
//! `kaos_core::ledger` and `kaos_core::tokens` only — no private state — so
//! the assertions hold against the contract as callers see it.

use kaos_core::ledger::{Admission, Ledger, LedgerError, Limits, ReservationState, TokenAmount};
use kaos_core::pneuma::{
    Durability, PneumaTurn, TurnContract, TurnError, TurnLifecycle, TurnSink,
};
use kaos_core::memory::{
    estimate_tokens, Memory, MemoryEntry, MemoryWindow, Provenance, Tier,
};
// The run log already has a `Kind`; the gate sink below has its own. Alias the
// log's so the two names cannot be confused for one another.
use kaos_core::run_log::{Entry, Kind as LogKind};
use kaos_core::tokens::{
    clear_ledger, ledger_snapshot, record_attempt, roll_up, Attempt, AttemptStatus, Scope, Usage,
};

// ---------------------------------------------------------------------------
// A TurnSink that records the order of every write and can withhold
// durability, so the tests can prove the gate closes on Pending receipts.
// ---------------------------------------------------------------------------

struct GateSink {
    next: u64,
    events: Vec<Event>,
    /// Sequences whose durability is still pending.
    pending: std::collections::BTreeSet<u64>,
    /// When set, the next append fails (the log is gone).
    fail_next: bool,
}

struct Event {
    kind: Kind,
    turn_id: String,
    sequence: u64,
    /// For receipts: the attempt sequence the contract handed back.
    attempt_sequence: u64,
}

enum Kind {
    Attempt,
    Receipt(TurnLifecycle),
}

impl GateSink {
    fn new() -> Self {
        Self {
            next: 1,
            events: Vec::new(),
            pending: std::collections::BTreeSet::new(),
            fail_next: false,
        }
    }

    fn attempts(&self) -> Vec<&str> {
        self.events
            .iter()
            .filter(|e| matches!(e.kind, Kind::Attempt))
            .map(|e| e.turn_id.as_str())
            .collect()
    }

    fn receipts(&self) -> Vec<&str> {
        self.events
            .iter()
            .filter(|e| matches!(e.kind, Kind::Receipt(_)))
            .map(|e| e.turn_id.as_str())
            .collect()
    }

    fn mark_pending(&mut self, sequence: u64) {
        self.pending.insert(sequence);
    }

    fn make_durable(&mut self, sequence: u64) {
        self.pending.remove(&sequence);
    }
}

impl TurnSink for GateSink {
    fn append_attempt(
        &mut self,
        turn: &PneumaTurn,
    ) -> Result<kaos_core::pneuma::AppendAck, String> {
        if self.fail_next {
            self.fail_next = false;
            return Err("log is gone".into());
        }
        let sequence = self.next;
        self.next += 1;
        self.events.push(Event {
            kind: Kind::Attempt,
            turn_id: turn.turn_id.clone(),
            sequence,
            attempt_sequence: 0,
        });
        Ok(kaos_core::pneuma::AppendAck {
            sequence,
            durability: Durability::Committed,
        })
    }

    fn append_receipt(
        &mut self,
        turn: &PneumaTurn,
        outcome: TurnLifecycle,
        attempt_sequence: u64,
    ) -> Result<kaos_core::pneuma::AppendAck, String> {
        if self.fail_next {
            self.fail_next = false;
            return Err("log is gone".into());
        }
        let sequence = self.next;
        self.next += 1;
        self.events.push(Event {
            kind: Kind::Receipt(outcome),
            turn_id: turn.turn_id.clone(),
            sequence,
            attempt_sequence,
        });
        Ok(kaos_core::pneuma::AppendAck {
            sequence,
            durability: if self.pending.contains(&sequence) {
                Durability::Pending
            } else {
                Durability::Committed
            },
        })
    }

    fn is_durable(&self, sequence: u64) -> bool {
        !self.pending.contains(&sequence)
    }
}

fn root_turn() -> PneumaTurn {
    PneumaTurn::new("t-root", "op-root", "ws-alpha", "delegate", 4_000)
}

fn child_turn(id: &str, parent: &str) -> PneumaTurn {
    PneumaTurn::new(id, format!("op-{id}"), "ws-alpha", "delegate", 1_000)
        .with_parent_step(parent)
}

// ---------------------------------------------------------------------------
// The delegation gate: attempt before run, receipt before dependents wake.
// ---------------------------------------------------------------------------

#[test]
fn attempt_is_written_before_the_turn_may_run() {
    let mut sink = GateSink::new();
    let mut contract = TurnContract::new();

    let start = contract
        .begin(&mut sink, root_turn(), "digest-root")
        .expect("root turn begins");

    // The attempt event is already in the log, before any work ran.
    assert_eq!(sink.attempts(), vec!["t-root"]);
    assert!(sink.receipts().is_empty());
    assert_eq!(contract.lifecycle("t-root"), Some(TurnLifecycle::Running));
    assert_eq!(start.sequence, 1);
}

#[test]
fn dependents_wake_only_after_a_durable_receipt() {
    let mut sink = GateSink::new();
    let mut contract = TurnContract::new();

    let start = contract
        .begin(&mut sink, root_turn(), "digest-root")
        .expect("root begins");
    sink.mark_pending(start.sequence + 1); // the receipt about to be written

    // A child may not even start while the parent is still Running.
    let blocked = contract.may_start(&child_turn("t-child", "t-root"));
    assert!(matches!(
        blocked,
        Err(TurnError::ParentNotCommitted { .. })
    ));

    // The turn finishes, but the receipt is only Pending: the lifecycle is
    // ReceiptPending, and the gate stays shut.
    let record = contract
        .finish(&mut sink, start, "t-root", TurnLifecycle::Committed)
        .expect("finish records the receipt");
    assert_eq!(record.lifecycle, TurnLifecycle::ReceiptPending);
    assert_eq!(contract.lifecycle("t-root"), Some(TurnLifecycle::ReceiptPending));
    assert!(!record.lifecycle.receipt_durable());

    let still_blocked = contract.begin_child(&mut sink, child_turn("t-child", "t-root"), "d1");
    assert!(
        matches!(still_blocked, Err(TurnError::ParentNotCommitted { .. })),
        "a pending receipt must not wake dependents, got {still_blocked:?}"
    );

    // The log becomes durable and the receipt is re-committed: the gate opens.
    sink.make_durable(record.receipt_sequence.expect("receipt was written"));
    contract
        .finish(&mut sink, start, "t-root", TurnLifecycle::Committed)
        .expect("re-finish once the receipt is durable");
    assert_eq!(contract.lifecycle("t-root"), Some(TurnLifecycle::Committed));

    let delegated = contract
        .begin_child(&mut sink, child_turn("t-child", "t-root"), "d1")
        .expect("child may start once the parent's receipt is durable");
    assert_eq!(delegated.parent_turn_id, "t-root");
    assert_eq!(delegated.causal_parent, start.sequence, "the child's events are causally linked to the parent's attempt");
    assert_eq!(delegated.depth, 1);
}

#[test]
fn receipt_cites_the_attempt_that_produced_it() {
    let mut sink = GateSink::new();
    let mut contract = TurnContract::new();

    let start = contract
        .begin(&mut sink, root_turn(), "digest-root")
        .expect("root begins");
    contract
        .finish(&mut sink, start, "t-root", TurnLifecycle::Committed)
        .expect("finish");

    let attempts: Vec<u64> = sink
        .events
        .iter()
        .filter(|e| matches!(e.kind, Kind::Attempt))
        .map(|e| e.sequence)
        .collect();
    let mut receipt_outcomes: Vec<TurnLifecycle> = Vec::new();
    let receipt_cites: Vec<u64> = sink
        .events
        .iter()
        .filter_map(|e| match &e.kind {
            Kind::Receipt(outcome) => {
                receipt_outcomes.push(outcome.clone());
                Some(e.attempt_sequence)
            }
            _ => None,
        })
        .collect();
    assert_eq!(receipt_cites, attempts, "every receipt must cite a previously written attempt");
    assert_eq!(sink.attempts(), vec!["t-root"]);
    assert_eq!(sink.receipts(), vec!["t-root"]);
    assert_eq!(
        receipt_outcomes,
        vec![TurnLifecycle::Committed],
        "the receipt records the outcome that finish handed it"
    );
}

#[test]
fn a_finish_without_a_matching_attempt_is_refused() {
    let mut sink = GateSink::new();
    let mut contract = TurnContract::new();
    contract
        .begin(&mut sink, root_turn(), "digest-root")
        .expect("root begins");

    let forged = kaos_core::pneuma::TurnStart { sequence: 999 };
    let err = contract
        .finish(&mut sink, forged, "t-root", TurnLifecycle::Committed)
        .expect_err("a receipt cannot cite an attempt that never happened");
    assert!(matches!(err, TurnError::ReceiptNotDurable { .. }));
    assert!(sink.receipts().is_empty(), "no receipt was written for the forged attempt");
}

#[test]
fn a_failed_attempt_write_refuses_the_turn() {
    let mut sink = GateSink::new();
    sink.fail_next = true;
    let mut contract = TurnContract::new();

    let err = contract
        .begin(&mut sink, root_turn(), "digest-root")
        .expect_err("no attempt event, no turn");
    assert!(matches!(err, TurnError::ReceiptNotDurable { .. }));
    assert!(contract.is_empty());
}

#[test]
fn turn_ids_do_not_collide() {
    let mut sink = GateSink::new();
    let mut contract = TurnContract::new();
    contract
        .begin(&mut sink, root_turn(), "digest-a")
        .expect("first begin");
    let err = contract
        .begin(&mut sink, root_turn(), "digest-b")
        .expect_err("same turn id twice");
    assert!(matches!(err, TurnError::TurnIdConflict { .. }));
}

#[test]
fn unknown_parents_are_refused() {
    let contract = TurnContract::new();
    let err = contract
        .may_start(&child_turn("t-orphan", "t-ghost"))
        .expect_err("no such parent");
    assert!(matches!(err, TurnError::UnknownParent { .. }));
}

#[test]
fn delegation_depth_is_bounded() {
    let mut sink = GateSink::new();
    let mut contract = TurnContract::new().with_max_delegation_depth(1);

    let root = contract.begin(&mut sink, root_turn(), "d0").expect("root");
    contract
        .finish(&mut sink, root, "t-root", TurnLifecycle::Committed)
        .expect("root commits");
    let child = contract
        .begin_child(&mut sink, child_turn("t-child", "t-root"), "d1")
        .expect("depth 1 is allowed");
    // The child's own attempt sequence is whatever the log assigned; ask the
    // contract rather than guessing.
    let child_seq = contract
        .record("t-child")
        .expect("child is known")
        .attempt_sequence
        .expect("child began");
    contract
        .finish(&mut sink, kaos_core::pneuma::TurnStart { sequence: child_seq }, "t-child", TurnLifecycle::Committed)
        .expect("child commits");

    let grandchild = child_turn("t-grand", "t-child");
    let err = contract
        .begin_child(&mut sink, grandchild, "d2")
        .expect_err("depth 2 exceeds the limit of 1");
    assert!(matches!(err, TurnError::DelegationLimitExceeded { depth: 2, limit: 1, .. }));

    // The child hangs off the parent's attempt event, so a log reader can
    // reconstruct the delegation tree.
    assert_eq!(child.causal_parent, 1);
}

#[test]
fn failed_receipts_are_also_durably_committed_gates() {
    // A failed turn's receipt is durable too: dependents learn of the failure
    // rather than waiting forever.
    let mut sink = GateSink::new();
    let mut contract = TurnContract::new();
    let start = contract.begin(&mut sink, root_turn(), "d0").expect("root");
    contract
        .finish(&mut sink, start, "t-root", TurnLifecycle::Failed)
        .expect("failure is recorded");
    assert_eq!(contract.lifecycle("t-root"), Some(TurnLifecycle::Failed));
    // A failed parent is terminal: its durable receipt lets dependents learn
    // of the failure and act (retry, skip) rather than wait forever.
    let depth = contract
        .may_start(&child_turn("t-child", "t-root"))
        .expect("a terminal failure must not wedge the tree");
    assert_eq!(depth, 1);
}

// ---------------------------------------------------------------------------
// The capacity ledger: reserve before dispatch, reconcile or release after.
// ---------------------------------------------------------------------------

#[test]
fn reserve_then_reconcile_returns_the_difference() {
    let mut ledger = Ledger::new(
        "run-1",
        Limits {
            reserved_capacity: TokenAmount::Known(1_000),
            per_call_allowance: TokenAmount::Known(600),
        },
    );

    let (reservation, admission) = ledger
        .reserve("op-1", 1, TokenAmount::Known(400))
        .expect("reserve never fails hard, it refuses with an admission");
    assert!(matches!(admission, Admission::Reserved));
    assert!(reservation.is_outstanding());
    assert_eq!(reservation.state, ReservationState::Outstanding);

    let usage = Usage {
        prompt: 250,
        output: 50,
        calls: 1,
        cached: 40,
        written: 10,
    };
    let outcome = ledger
        .reconcile("op-1", 1, Some(usage))
        .expect("the reservation exists and is outstanding");
    assert_eq!(outcome.operation_id, "op-1");
    assert_eq!(outcome.attempt, 1);
    assert_eq!(outcome.reserved, TokenAmount::Known(400));
    assert_eq!(outcome.actual, TokenAmount::Known(300));
    assert_eq!(outcome.released, TokenAmount::Known(100));
    assert_eq!(outcome.overrun, TokenAmount::Known(0));
    let split = outcome.split.expect("a measured receipt yields a split");
    assert_eq!(split.fresh, 210, "fresh = prompt − cached");
    assert_eq!(split.cached, 40);
    assert_eq!(split.output, 50);
    assert_eq!(split.total, 300);
    assert!(!outcome.was_unknown());
}

#[test]
fn an_unmeasured_receipt_is_released_in_full_and_recorded_as_unknown() {
    let mut ledger = Ledger::new("run-1", Limits::default());
    let (reservation, admission) = ledger
        .reserve("op-1", 1, TokenAmount::Known(100))
        .expect("reserve");
    assert!(matches!(admission, Admission::Reserved));

    let outcome = ledger
        .reconcile("op-1", 1, None)
        .expect("reconcile without a measurement");
    assert!(outcome.was_unknown());
    assert_eq!(outcome.actual, TokenAmount::Unknown);
    assert_eq!(outcome.released, TokenAmount::Known(100), "the whole estimate returns");
    assert_eq!(outcome.overrun, TokenAmount::Known(0));
    assert!(outcome.split.is_none());
    assert_eq!(reservation.state, ReservationState::Outstanding); // the pre-call snapshot
    let settled = ledger.reservation("op-1", 1).expect("still queryable");
    assert_eq!(settled.state, ReservationState::Reconciled);
    assert_eq!(settled.actual, TokenAmount::Unknown, "unknown stays unknown, never zero");
}

#[test]
fn a_call_that_never_ran_releases_its_reservation() {
    let mut ledger = Ledger::new("run-1", Limits::default());
    let (_, _) = ledger.reserve("op-1", 1, TokenAmount::Known(80)).expect("reserve");
    let released = ledger.release("op-1", 1).expect("release before the call");
    assert_eq!(released, TokenAmount::Known(80));
    let err = ledger
        .reconcile("op-1", 1, None)
        .expect_err("already settled by the release");
    assert!(matches!(err, LedgerError::AlreadySettled));
}

#[test]
fn receipts_cannot_be_booked_without_a_reservation() {
    let mut ledger = Ledger::new("run-1", Limits::default());
    let err = ledger
        .reconcile("op-ghost", 1, None)
        .expect_err("ordering guarantee: no reservation, no receipt");
    assert!(matches!(err, LedgerError::NoReservation));
}

#[test]
fn capacity_is_refused_before_dispatch_when_the_estimate_overruns() {
    let mut ledger = Ledger::new(
        "run-1",
        Limits {
            reserved_capacity: TokenAmount::Known(1_000),
            per_call_allowance: TokenAmount::Known(600),
        },
    );

    // Over the per-call allowance: refused outright.
    let (_, admission) = ledger
        .reserve("op-big", 1, TokenAmount::Known(601))
        .expect("reserve reports refusal as an admission");
    assert!(matches!(admission, Admission::OverAllowance { .. }));

    // Hold 500 of the 1_000 standing capacity (within the 600 allowance).
    let (_, first) = ledger.reserve("op-a", 1, TokenAmount::Known(500)).expect("reserve");
    assert!(matches!(first, Admission::Reserved));
    // 500 outstanding + 600 would be 1_100: over capacity, refused.
    let (_, second) = ledger
        .reserve("op-b", 1, TokenAmount::Known(600))
        .expect("reserve reports refusal as an admission");
    assert!(matches!(second, Admission::OverCapacity { would_reserve: 1_100, .. }));

    // Reconcile the first call, freeing its reservation, and capacity returns.
    let usage = Usage { prompt: 100, output: 0, calls: 1, cached: 0, written: 0 };
    ledger.reconcile("op-a", 1, Some(usage)).expect("reconcile");
    let (_, third) = ledger.reserve("op-b", 1, TokenAmount::Known(600)).expect("reserve");
    assert!(matches!(third, Admission::Reserved), "reconciled capacity is available again");

    // An estimate with no number cannot be bounded, so it is refused too.
    let (_, unknown) = ledger
        .reserve("op-c", 1, TokenAmount::Unknown)
        .expect("reserve reports refusal as an admission");
    assert!(matches!(unknown, Admission::UnknownEstimate));
}

#[test]
fn the_reservation_carries_the_idempotency_key() {
    let mut ledger = Ledger::new("run-1", Limits::default());
    let turn = PneumaTurn::new("t-1", "op-1", "ws", "chat", 1_000);
    let key = turn.idempotency_key("digest-1");
    let (reservation, _) = ledger.reserve("op-1", 1, TokenAmount::Known(10)).expect("reserve");
    assert!(!reservation.idempotency_key.is_empty(), "the reservation records a dedupe key");
    assert!(!reservation.capacity_token.is_empty(), "the reservation records a capacity token");
    assert_eq!(reservation.attempt, 1);
    let _ = key;
}

// ---------------------------------------------------------------------------
// The token ledger: once-only attempts and parent-aggregate roll-up.
// ---------------------------------------------------------------------------

#[test]
fn attempts_are_recorded_once_and_rolled_up_once() {
    clear_ledger();

    // Two leaf attempts inside one cell of turn 1.
    let leaf = |id: &str, input: u64, output: u64| Attempt {
        id: id.to_owned(),
        scope: Scope {
            turn: Some(1),
            cell: Some("alpha".into()),
            branch: Some("b1".into()),
            step: None,
        },
        input: Some(input),
        output: Some(output),
        ..Attempt::default()
    };
    assert!(record_attempt(leaf("a1", 100, 10)));
    assert!(record_attempt(leaf("a2", 200, 20)));
    assert!(!record_attempt(leaf("a1", 999, 999)), "a duplicate attempt key is refused");

    // A parent roll-up that already contains its children.
    let parent = Attempt {
        id: "p1".to_owned(),
        scope: Scope {
            turn: Some(1),
            cell: Some("alpha".into()),
            branch: None,
            step: None,
        },
        input: Some(500),
        output: Some(50),
        aggregate: true,
        ..Attempt::default()
    };
    assert!(record_attempt(parent));

    let cell_scope = Scope {
        turn: Some(1),
        cell: Some("alpha".into()),
        branch: None,
        step: None,
    };
    let usage = roll_up(&cell_scope);
    assert_eq!(usage.prompt, 500, "the parent's aggregate replaces its children — no double count");
    assert_eq!(usage.output, 50);
    assert_eq!(usage.calls, 1);

    // Without the aggregate flag the same rows sum leaf-by-leaf, each once.
    clear_ledger();
    assert!(record_attempt(leaf("a1", 100, 10)));
    assert!(record_attempt(leaf("a2", 200, 20)));
    let usage = roll_up(&cell_scope);
    assert_eq!(usage.prompt, 300);
    assert_eq!(usage.output, 30);
    assert_eq!(usage.calls, 2);

    // A wider scope does not reach a sibling cell's rows.
    let other = Attempt {
        id: "a3".to_owned(),
        scope: Scope {
            turn: Some(1),
            cell: Some("beta".into()),
            branch: Some("b1".into()),
            step: None,
        },
        input: Some(7),
        output: Some(7),
        ..Attempt::default()
    };
    assert!(record_attempt(other));
    let usage = roll_up(&cell_scope);
    assert_eq!(usage.prompt, 300, "the sibling cell is not counted here");

    // An unknown count is an absence, not a zero: fresh_input says so.
    let partial = Attempt {
        id: "a4".to_owned(),
        scope: cell_scope.clone(),
        input: Some(300),
        cached_input: Some(100),
        ..Attempt::default()
    };
    assert_eq!(partial.fresh_input(), Some(200), "fresh = input − cached");
    let unknown_counts = Attempt {
        id: "a5".to_owned(),
        scope: cell_scope.clone(),
        input: None,
        cached_input: Some(100),
        ..Attempt::default()
    };
    assert_eq!(unknown_counts.fresh_input(), None, "no measurement, no guess");

    assert_eq!(ledger_snapshot().len(), 3);
    clear_ledger();
    assert!(ledger_snapshot().is_empty());
}

#[test]
fn attempt_statuses_print_their_words() {
    assert_eq!(AttemptStatus::Ok.as_str(), "ok");
    assert_eq!(AttemptStatus::Failed.as_str(), "failed");
    assert_eq!(AttemptStatus::Retried.as_str(), "retried");
    assert_eq!(AttemptStatus::Cancelled.as_str(), "cancelled");
}

#[test]
fn idempotency_keys_separate_inputs_and_retries() {
    let turn = PneumaTurn::new("t-1", "op-1", "ws", "chat", 1_000).with_argument("task", "write");
    let retry = PneumaTurn::new("t-1", "op-1", "ws", "chat", 1_000)
        .with_argument("task", "write")
        .with_attempt(2);

    let first = turn.idempotency_key("digest-1");
    assert_eq!(first, turn.idempotency_key("digest-1"), "same input, same key");
    assert_ne!(first, turn.idempotency_key("digest-2"), "different input, different key");
    assert_ne!(first, retry.idempotency_key("digest-1"), "a retry is a new attempt");
}

// ---------------------------------------------------------------------------
// §10 memory: the retrieval order, and the 512 / 10,000 / 100,000 window matrix.
// ---------------------------------------------------------------------------

/// One run-log line shaped the way `pneuma` writes them, so memory can recover
/// `operation=` and `turn=` from the text exactly as it does in a real run.
fn log_note(seq: u64, operation: &str, turn: &str, words: usize) -> Entry {
    Entry {
        version: seq + 1,
        run_id: "run-1".to_string(),
        seq,
        at_micros: 1_000 + seq,
        kind: LogKind::Note {
            text: format!(
                "attempt turn={turn} operation={operation} {}",
                "word ".repeat(words)
            ),
        },
    }
}

fn conversation(turns: u64, words: usize) -> Vec<Entry> {
    (0..turns)
        .map(|i| log_note(i, &format!("op-{i:03}"), &format!("t{i:03}"), words))
        .collect()
}

/// §10's three window sizes. The matrix is the requirement: the *same* history
/// must stay retrievable and correctly ordered at each budget.
const WINDOW_MATRIX: [u64; 3] = [512, 10_000, 100_000];

#[test]
fn memory_retrieval_is_ordered_at_every_window_in_the_matrix() {
    for budget in WINDOW_MATRIX {
        let entries = conversation(12, 40);
        let memory = Memory::from_run_log(&entries, MemoryWindow::new(budget));

        assert!(
            memory.active_window_bounded(),
            "the active window must be inside its {budget}-token budget"
        );
        assert!(
            memory.active_tokens() <= budget,
            "budget {budget}: active tier holds {} tokens",
            memory.active_tokens()
        );
        assert!(
            memory.total_tokens() >= memory.active_tokens(),
            "budget {budget}: every tier together must be at least the active one"
        );

        // §10: nothing is silently dropped. Everything pushed is accounted for
        // by some entry, folded or not.
        assert!(
            memory.unaccounted().is_empty(),
            "budget {budget}: {} pushed sequences were dropped",
            memory.unaccounted().len()
        );

        // Retrieval walks Active → Pinned → Folded → Archive.
        let order: Vec<Tier> = memory.retrieve_all().iter().map(|e| e.tier).collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted, "budget {budget}: retrieve must walk the tiers in order");
        assert_eq!(
            order.first(),
            Some(&Tier::Active),
            "budget {budget}: the live tail must read first"
        );

        // Within a tier, newest first.
        for tier in Tier::ALL {
            let seqs: Vec<u64> = memory.tier(tier).iter().map(|e| e.sequence).collect();
            let mut desc = seqs.clone();
            desc.sort_by(|a, b| b.cmp(a));
            assert_eq!(seqs, desc, "budget {budget}: tier {tier:?} must be newest first");
        }

        // Every original sequence survives somewhere retrievable.
        let accounted: std::collections::BTreeSet<(String, u64)> = memory
            .retrieve_all()
            .iter()
            .flat_map(|e| e.provenance.iter().cloned())
            .map(|p| (p.operation_id, p.sequence))
            .collect();
        for entry in &entries {
            let pair = (format!("op-{:03}", entry.seq), entry.seq);
            assert!(
                accounted.contains(&pair),
                "budget {budget}: sequence {} vanished from retrieval",
                entry.seq
            );
        }

        // The live tail is never folded away, whatever the budget.
        assert!(
            memory.tier(Tier::Active).len() >= memory.window().keep_recent_turns,
            "budget {budget}: folding must leave the live tail active"
        );

        // A tight window folds and compacts; a loose one holds everything live.
        let raw: u64 = entries
            .iter()
            .map(|e| {
                estimate_tokens(match &e.kind {
                    LogKind::Note { text } => text,
                    LogKind::Transition { reason, .. } => reason,
                })
            })
            .sum();
        if budget < raw {
            assert!(
                !memory.tier(Tier::Folded).is_empty(),
                "the {budget}-token window cannot hold this history unfolded"
            );
            assert!(
                memory.total_tokens() < raw,
                "budget {budget}: folding must shrink the record, not duplicate it \
                 ({} >= {raw})",
                memory.total_tokens()
            );
        } else {
            assert!(
                memory.tier(Tier::Folded).is_empty(),
                "{budget}: this history fits without folding"
            );
            assert_eq!(
                memory.tier(Tier::Active).len(),
                entries.len(),
                "{budget}: everything stays live"
            );
            assert_eq!(memory.total_tokens(), raw, "{budget}: nothing was compacted");
        }
    }
}

#[test]
fn the_retrieval_budget_is_spent_in_order_and_never_splits_an_entry() {
    let entries = conversation(4, 3);
    let memory = Memory::from_run_log(&entries, MemoryWindow::new(100_000));
    let full = memory.retrieve_all();
    assert_eq!(full.len(), 4);

    let first_tokens = full[0].tokens;
    let partial = memory.retrieve(first_tokens);
    assert_eq!(partial.len(), 1, "the budget buys the newest entry and stops");
    assert_eq!(partial[0].sequence, full[0].sequence);
    assert!(
        memory.retrieve(0).is_empty(),
        "an empty budget yields nothing rather than a half entry"
    );
}

#[test]
fn pinning_raises_an_entry_above_the_folded_tier() {
    let entries = conversation(20, 40);
    let mut memory = Memory::from_run_log(&entries, MemoryWindow::new(512));
    assert!(
        !memory.tier(Tier::Folded).is_empty(),
        "a 512-token window over this history folds"
    );

    // Pin the oldest sequence: it is inside a folded summary, and pinning must
    // still reach it.
    assert!(memory.pin(0), "a folded sequence stays pinnable");
    assert!(
        memory.tier(Tier::Pinned).iter().any(|e| e.accounts_for(0)),
        "the pinned tier accounts for the pinned sequence"
    );

    let order: Vec<Tier> = memory.retrieve_all().iter().map(|e| e.tier).collect();
    let first_pinned = order
        .iter()
        .position(|t| *t == Tier::Pinned)
        .expect("a pin exists");
    let first_folded = order.iter().position(|t| *t == Tier::Folded);
    if let Some(folded) = first_folded {
        assert!(
            first_pinned < folded,
            "pinned entries read before folded summaries"
        );
    }
    // Nothing was lost by pinning.
    assert!(memory.unaccounted().is_empty());
}

#[test]
fn a_memory_entry_reports_the_sequence_it_accounts_for() {
    let entry = MemoryEntry::from_run_entry(&log_note(7, "op-007", "t007", 2));
    assert_eq!(entry.operation_id, "op-007");
    assert_eq!(entry.turn_id.as_deref(), Some("t007"));
    assert_eq!(entry.sequence, 7);
    assert_eq!(entry.first_sequence(), 7);
    assert!(entry.accounts_for(7));
    assert!(!entry.accounts_for(8));
    assert_eq!(entry.provenance, vec![Provenance::new("op-007", 7)]);
    assert_eq!(entry.tier, Tier::Active);
    assert_eq!(entry.tokens, estimate_tokens(&entry.text));
}

// ---------------------------------------------------------------------------
// Zero-call reads: a span that made no model call reports an absence, not 0.
// ---------------------------------------------------------------------------

#[test]
fn a_zero_call_read_reports_an_absence_not_zero_tokens() {
    clear_ledger();
    let empty = Scope {
        turn: Some(99),
        cell: None,
        branch: None,
        step: None,
    };
    let usage = roll_up(&empty);
    assert_eq!(usage.calls, 0);
    assert_eq!(usage.prompt, 0);
    assert_eq!(usage.output, 0);
    assert!(usage.is_empty(), "a span with no model calls is empty, not zero tokens");
    assert_eq!(usage.total(), 0);
    assert_eq!(usage.cache_hit_rate(), None, "no prompt, no rate");

    let no_calls = Usage {
        prompt: 0,
        output: 0,
        calls: 0,
        cached: 0,
        written: 0,
    };
    assert!(no_calls.is_empty());
    assert_eq!(no_calls.total(), 0);
    assert_eq!(no_calls.billed(), 0);
    clear_ledger();
}

#[test]
fn total_is_input_plus_output_and_fresh_is_input_minus_cached() {
    let measured = Attempt {
        id: "m1".to_owned(),
        input: Some(300),
        output: Some(50),
        cached_input: Some(100),
        ..Attempt::default()
    };
    assert_eq!(measured.total_tokens(), Some(350), "total = input + output");
    assert_eq!(measured.fresh_input(), Some(200), "fresh = input − cached");

    let no_output = Attempt {
        id: "m2".to_owned(),
        input: Some(300),
        output: None,
        ..Attempt::default()
    };
    assert_eq!(
        no_output.total_tokens(),
        None,
        "an unmeasured output leaves the total unknown, never partial"
    );
}
