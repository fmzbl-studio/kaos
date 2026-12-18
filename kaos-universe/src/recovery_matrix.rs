//! The recovery matrix — what may happen when a run stops between steps.
//!
//! Implements the four branches of the recovery matrix in
//! `docs/MULTIVERSE.md` §08 ("Recovery matrix") on the record contracts
//! of §06 ("Request, receipt and event contracts"), worded as the plan words
//! them:
//!
//! - **Before dispatch** recover the queued request after checking that its
//!   authorization remains current.
//! - **During an external write** inspect the receiver's receipt or the
//!   resulting artifact. If neither establishes the outcome, hold for review.
//!   Do not promise exactly-once execution across an arbitrary external
//!   service.
//! - **After success but before the next step** replay the committed receipt
//!   and advance once. A duplicate receipt must leave the projection
//!   unchanged.
//! - **After cancellation** retain late evidence for audit, suppress
//!   downstream dispatch and explain what already ran.
//!
//! The module is a pure decision core: no clock, no I/O, no host policy. The
//! host supplies times, the writer ledger and artifacts; this module says
//! what the run may do next, so the same decisions hold on every host.
//! Precedents in this tree — [`crate::abraxas::worker::ReceiptClaim`] (a
//! claim held until the answer is acknowledged) and the delivery journal with
//! `abandon_round` in `delivery_dispatch.rs` — are patterns to align with,
//! not dependencies: a later wiring pass attaches this module. Keep
//! host-specific policy outside the language.

use std::collections::BTreeMap;

/// Version of the recovery payload shapes. §06: version the contract
/// independently of the user-facing terminology, and let old readers skip
/// optional display fields.
pub const PAYLOAD_VERSION: u32 = 1;

/// §06 run header: the schema version, run ID, program and module digests,
/// input digest, runtime version, budget profile and parent run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunHeader {
    pub schema_version: u32,
    pub run: String,
    pub program_digest: String,
    pub module_digests: Vec<(String, String)>,
    pub input_digest: String,
    pub runtime_version: String,
    pub budget_profile: String,
    pub parent: Option<String>,
}

/// §06 request: a stable operation ID, parent step, scope, capability, typed
/// arguments, attempt number, deadline and maximum resource allowance.
/// Arguments are ordered name/value pairs; the types live in the capability's
/// own contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub operation: String,
    pub parent_step: Option<String>,
    pub scope: String,
    pub capability: String,
    pub arguments: Vec<(String, String)>,
    pub attempt: u32,
    pub deadline: u64,
    pub allowance: u64,
}

/// §06 decision: allowed, held or refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ruling {
    Allowed,
    Held,
    Refused,
}

/// §06 decision: records allowed, held or refused, the applicable policy
/// revision, approved scope, actor and expiration. Private credentials stay
/// outside the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub ruling: Ruling,
    pub policy_revision: u32,
    pub scope: String,
    pub actor: String,
    pub expiration: u64,
}

impl Decision {
    /// §08 branch 1: whether the authorization remains current at `now` — it
    /// was allowed and has not expired. Current means strictly before the
    /// expiration instant; at the instant itself the authorization is spent.
    pub fn authorization_current(&self, now: u64) -> bool {
        self.ruling == Ruling::Allowed && now < self.expiration
    }
}

/// §06 receipt outcome. `Uncertain` means external work may have completed
/// without a durable receipt; §06 says resolve it through reconciliation
/// before any repeat, which branch 2 enforces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    Failed,
    Uncertain,
    Cancelled,
}

/// §06 receipt usage: the attempt's measured provider spend. §11 keeps
/// measurement, estimates and billing separate; this carries only the
/// measured counts, with unknown usage left absent by the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
}

/// §06 receipt: identifies the operation and attempt, outcome, value or
/// artifact reference, diagnostic, usage and start and finish times. Times
/// are milliseconds on the host's monotonic clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub operation: String,
    pub attempt: u32,
    pub outcome: Outcome,
    pub value: Option<String>,
    pub artifact: Option<String>,
    pub diagnostic: Option<String>,
    pub usage: Usage,
    pub start: u64,
    pub finish: u64,
}

impl Receipt {
    /// §08: an explicit retry creates another attempt under the same logical
    /// operation, so a duplicate receipt is the same operation *and* the same
    /// attempt — the deduplication key.
    pub fn same_effort(&self, other: &Receipt) -> bool {
        self.operation == other.operation && self.attempt == other.attempt
    }
}

/// §06 event durability status. `Committed` events are durable and move the
/// run cursor; `Volatile` events were written but never committed; `Lost` is
/// for a tail the restart found missing (§15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durability {
    Committed,
    Volatile,
    Lost,
}

/// What an event records. Shapes are payload version [`PAYLOAD_VERSION`]; a
/// new shape gets a new version so old readers can skip it (§06).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventPayload {
    Requested {
        operation: String,
    },
    Authorized {
        operation: String,
        actor: String,
    },
    ReceiptCommitted {
        operation: String,
        attempt: u32,
        outcome: Outcome,
    },
    EstablishedByArtifact {
        operation: String,
        attempt: u32,
        artifact: String,
    },
    WriteSkipped {
        operation: String,
        idempotency_key: String,
    },
    Advanced {
        operation: String,
    },
    HeldForReview {
        operation: String,
        reason: String,
    },
    Cancelled {
        operation: String,
        explanation: String,
    },
    LateEvidenceRetained {
        operation: String,
        attempt: u32,
    },
}

/// §06 event: carries a monotonic sequence within the run, causal parent,
/// payload version and durability status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub sequence: u64,
    pub causal_parent: Option<u64>,
    pub payload_version: u32,
    pub durability: Durability,
    pub payload: EventPayload,
}

/// One projection of the committed run — the single view every client
/// consumes (§03). Receipts are keyed by `(operation, attempt)`, the
/// deduplication key that makes a duplicate receipt a no-op.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Projection {
    pub header: Option<RunHeader>,
    pub events: Vec<Event>,
    pub receipts: BTreeMap<(String, u32), Receipt>,
    /// §08 step 3: the run cursor — the last committed event sequence.
    pub cursor: u64,
    pub cancelled: bool,
    pub downstream_suppressed: bool,
}

impl Projection {
    /// Append one event. The sequence is monotonic within the run and the
    /// causal parent is the previous event, so the log reads as one chain.
    /// The run cursor moves only for a committed event: dependent cells wake
    /// only after the record is durable (§08 step 3).
    pub fn append(&mut self, payload: EventPayload, durability: Durability) -> u64 {
        let sequence = self.events.last().map(|event| event.sequence + 1).unwrap_or(1);
        let causal_parent = self.events.last().map(|event| event.sequence);
        self.events.push(Event {
            sequence,
            causal_parent,
            payload_version: PAYLOAD_VERSION,
            durability,
            payload,
        });
        if durability == Durability::Committed {
            self.cursor = sequence;
        }
        sequence
    }
}

/// Whether the run may dispatch anything new: false once cancelled or
/// explicitly suppressed (§08 branch 4).
pub fn dispatch_allowed(projection: &Projection) -> bool {
    !projection.cancelled && !projection.downstream_suppressed
}

/// §08 branch 4: explain what already ran, from the committed receipts, in
/// key order so the explanation is stable.
pub fn explain_what_already_ran(projection: &Projection) -> String {
    if projection.receipts.is_empty() {
        return "nothing had run yet".to_string();
    }
    let parts: Vec<String> = projection
        .receipts
        .iter()
        .map(|((operation, attempt), receipt)| format!("{operation}#{attempt} {:?}", receipt.outcome))
        .collect();
    format!("already ran: {}", parts.join(", "))
}

/// §08 branch 1 — before dispatch: what may happen to the queued request.
/// The caller keeps the request; the verdict says what to do with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreDispatchRecovery {
    /// The authorization is still current: recover the queued request and
    /// dispatch it.
    RecoverQueue,
    /// The authorization lapsed: requeue as held for a fresh decision. A
    /// lapsed authorization must never be dispatched on its old strength.
    RequireReauthorization,
    /// The run was cancelled: downstream dispatch is suppressed and the
    /// explanation says what already ran (§08 branch 4).
    Suppressed {
        explanation: String,
    },
}

/// §08 branch 1: recover the queued request after checking that its
/// authorization remains current.
pub fn recover_before_dispatch(
    decision: &Decision,
    projection: &Projection,
    now: u64,
) -> PreDispatchRecovery {
    if !dispatch_allowed(projection) {
        return PreDispatchRecovery::Suppressed {
            explanation: explain_what_already_ran(projection),
        };
    }
    if decision.authorization_current(now) {
        PreDispatchRecovery::RecoverQueue
    } else {
        PreDispatchRecovery::RequireReauthorization
    }
}

/// One external write the host performed or may have performed. The
/// idempotency key comes from the dispatch protocol (§08 step 1: assign a
/// lease and an idempotency key to work that supports deduplication).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalWrite {
    pub operation: String,
    pub attempt: u32,
    pub idempotency_key: String,
    pub target: String,
}

/// How many times the host invoked the external writer per idempotency key —
/// the counter §08 asks the fixture to keep on a fake external writer.
pub type WriterLedger = BTreeMap<String, u64>;

/// §08 branch 2 — during an external write: how the outcome was established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalVerdict {
    /// The receiver's receipt establishes the outcome. No repeat.
    Established {
        receipt: Receipt,
    },
    /// The resulting artifact establishes the outcome without a receiver
    /// receipt. No repeat.
    EstablishedByArtifact {
        operation: String,
        attempt: u32,
        artifact: String,
    },
    /// The idempotency key says this write already went out: do not write
    /// again. The count lets the fixture assert zero duplicate writes.
    AlreadyApplied {
        operation: String,
        idempotency_key: String,
        applications: u64,
    },
    /// Neither the receiver's receipt nor the resulting artifact establishes
    /// the outcome: hold for review. This verdict offers no write and no
    /// repeat — an arbitrary external service gets at-least-once handling at
    /// best, never a promised exactly-once replay.
    HoldForReview {
        operation: String,
        attempt: u32,
        reason: String,
    },
}

impl ExternalVerdict {
    /// Whether the verdict settles the outcome well enough to move on.
    pub fn established(&self) -> bool {
        matches!(
            self,
            ExternalVerdict::Established { .. } | ExternalVerdict::EstablishedByArtifact { .. }
        )
    }
}

/// §08 branch 2: inspect the receiver's receipt or the resulting artifact.
/// If neither establishes the outcome, hold for review.
pub fn inspect_external_write(
    write: &ExternalWrite,
    receiver_receipt: Option<&Receipt>,
    artifact: Option<&str>,
    ledger: &WriterLedger,
) -> ExternalVerdict {
    if let Some(receipt) = receiver_receipt {
        if receipt.operation == write.operation
            && receipt.attempt == write.attempt
            && receipt.outcome != Outcome::Uncertain
        {
            return ExternalVerdict::Established {
                receipt: receipt.clone(),
            };
        }
    }
    if let Some(artifact) = artifact {
        return ExternalVerdict::EstablishedByArtifact {
            operation: write.operation.clone(),
            attempt: write.attempt,
            artifact: artifact.to_string(),
        };
    }
    if let Some(applications) = ledger.get(&write.idempotency_key) {
        return ExternalVerdict::AlreadyApplied {
            operation: write.operation.clone(),
            idempotency_key: write.idempotency_key.clone(),
            applications: *applications,
        };
    }
    ExternalVerdict::HoldForReview {
        operation: write.operation.clone(),
        attempt: write.attempt,
        reason: "neither the receiver's receipt nor the resulting artifact establishes the outcome; \
                 holding for review instead of repeating an external write"
            .to_string(),
    }
}

/// Record an external-write verdict in the projection so the audit trail
/// shows how the outcome was established, or why it is held.
pub fn note_verdict(projection: &mut Projection, verdict: &ExternalVerdict) {
    let payload = match verdict {
        ExternalVerdict::Established { receipt } => EventPayload::ReceiptCommitted {
            operation: receipt.operation.clone(),
            attempt: receipt.attempt,
            outcome: receipt.outcome,
        },
        ExternalVerdict::EstablishedByArtifact {
            operation,
            attempt,
            artifact,
        } => EventPayload::EstablishedByArtifact {
            operation: operation.clone(),
            attempt: *attempt,
            artifact: artifact.clone(),
        },
        ExternalVerdict::AlreadyApplied {
            operation,
            idempotency_key,
            ..
        } => EventPayload::WriteSkipped {
            operation: operation.clone(),
            idempotency_key: idempotency_key.clone(),
        },
        ExternalVerdict::HoldForReview {
            operation,
            reason,
            ..
        } => EventPayload::HeldForReview {
            operation: operation.clone(),
            reason: reason.clone(),
        },
    };
    projection.append(payload, Durability::Committed);
}

/// What replaying a receipt did to the projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advance {
    /// First sighting: the receipt is committed and the projection advances
    /// once.
    Advanced {
        sequence: u64,
    },
    /// §08: a duplicate receipt must leave the projection unchanged — it did.
    Duplicate,
    /// The same operation and attempt came back with a different receipt. The
    /// projection is unchanged; the conflict is reported for review rather
    /// than overwriting a committed outcome.
    Conflict {
        committed: Receipt,
        offered: Receipt,
    },
    /// The run was cancelled or suppressed: no advance (§08 branch 4).
    Suppressed,
}

/// §08 branch 3 — after success but before the next step: replay the
/// committed receipt and advance once. A duplicate receipt leaves the
/// projection unchanged.
pub fn replay_committed_receipt(projection: &mut Projection, receipt: &Receipt) -> Advance {
    if !dispatch_allowed(projection) {
        return Advance::Suppressed;
    }
    let key = (receipt.operation.clone(), receipt.attempt);
    match projection.receipts.get(&key) {
        Some(committed) if *committed == *receipt => return Advance::Duplicate,
        Some(committed) => {
            return Advance::Conflict {
                committed: committed.clone(),
                offered: receipt.clone(),
            };
        }
        None => {}
    }
    projection.receipts.insert(key, receipt.clone());
    projection.append(
        EventPayload::ReceiptCommitted {
            operation: receipt.operation.clone(),
            attempt: receipt.attempt,
            outcome: receipt.outcome,
        },
        Durability::Committed,
    );
    let advanced_at = projection.append(
        EventPayload::Advanced {
            operation: receipt.operation.clone(),
        },
        Durability::Committed,
    );
    Advance::Advanced {
        sequence: advanced_at,
    }
}

/// What the run did with evidence that arrived after cancellation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancellationReport {
    /// §08: retain late evidence for audit.
    pub evidence_retained: bool,
    /// §08: suppress downstream dispatch.
    pub dispatch_suppressed: bool,
    /// §08: explain what already ran.
    pub explanation: String,
}

/// §08 branch 4 — after cancellation: retain late evidence for audit,
/// suppress downstream dispatch and explain what already ran. Idempotent: a
/// receipt retained twice is still one audit record.
pub fn after_cancellation(projection: &mut Projection, late: Option<&Receipt>) -> CancellationReport {
    projection.cancelled = true;
    projection.downstream_suppressed = true;
    if let Some(receipt) = late {
        let key = (receipt.operation.clone(), receipt.attempt);
        if !projection.receipts.contains_key(&key) {
            projection.receipts.insert(key, receipt.clone());
            projection.append(
                EventPayload::LateEvidenceRetained {
                    operation: receipt.operation.clone(),
                    attempt: receipt.attempt,
                },
                Durability::Committed,
            );
        }
    }
    CancellationReport {
        evidence_retained: late.is_some(),
        dispatch_suppressed: projection.downstream_suppressed,
        explanation: explain_what_already_ran(projection),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt(operation: &str, attempt: u32, outcome: Outcome) -> Receipt {
        Receipt {
            operation: operation.to_string(),
            attempt,
            outcome,
            value: Some("done".to_string()),
            artifact: None,
            diagnostic: None,
            usage: Usage {
                input: 10,
                cached: 0,
                output: 5,
            },
            start: 100,
            finish: 200,
        }
    }

    fn allowed_decision(expires: u64) -> Decision {
        Decision {
            ruling: Ruling::Allowed,
            policy_revision: 3,
            scope: "release".to_string(),
            actor: "the person".to_string(),
            expiration: expires,
        }
    }

    fn external_write(operation: &str) -> ExternalWrite {
        ExternalWrite {
            operation: operation.to_string(),
            attempt: 1,
            idempotency_key: format!("{operation}/1"),
            target: "release-feed".to_string(),
        }
    }

    /// Before dispatch — an authorization that is still current recovers the
    /// queued request, so a restart before dispatch continues the run.
    #[test]
    fn current_authorization_recovers_the_queued_request() {
        let decision = allowed_decision(2_000);
        let projection = Projection::default();
        assert_eq!(
            recover_before_dispatch(&decision, &projection, 1_000),
            PreDispatchRecovery::RecoverQueue,
            "an unexpired allowed decision recovers the queued request"
        );
    }

    /// Before dispatch — a lapsed authorization holds the request for a
    /// fresh decision. Current means strictly before the expiration instant:
    /// at that instant the authorization is spent.
    #[test]
    fn lapsed_authorization_requires_reauthorization() {
        let decision = allowed_decision(2_000);
        let projection = Projection::default();
        assert_eq!(
            recover_before_dispatch(&decision, &projection, 2_000),
            PreDispatchRecovery::RequireReauthorization,
            "at the expiration instant the authorization is no longer current"
        );
        assert_eq!(
            recover_before_dispatch(&decision, &projection, 2_001),
            PreDispatchRecovery::RequireReauthorization,
            "past the expiration instant the authorization is no longer current"
        );
        let held = Decision {
            ruling: Ruling::Held,
            ..allowed_decision(2_000)
        };
        assert_eq!(
            recover_before_dispatch(&held, &projection, 1_000),
            PreDispatchRecovery::RequireReauthorization,
            "a held decision authorizes nothing, however fresh"
        );
        let refused = Decision {
            ruling: Ruling::Refused,
            ..allowed_decision(2_000)
        };
        assert_eq!(
            recover_before_dispatch(&refused, &projection, 1_000),
            PreDispatchRecovery::RequireReauthorization,
            "a refused request ends that attempt (§06)"
        );
    }

    /// Before dispatch — a cancelled run suppresses the queued request and
    /// explains what already ran, even though the authorization is current.
    #[test]
    fn a_cancelled_run_suppresses_the_queued_request() {
        let decision = allowed_decision(2_000);
        let mut projection = Projection::default();
        assert_eq!(
            replay_committed_receipt(&mut projection, &receipt("inspect", 1, Outcome::Succeeded)),
            Advance::Advanced { sequence: 2 },
            "{}",
            explain_what_already_ran(&projection)
        );
        after_cancellation(&mut projection, None);
        match recover_before_dispatch(&decision, &projection, 1_000) {
            PreDispatchRecovery::Suppressed { explanation } => {
                assert!(
                    explanation.contains("inspect#1 Succeeded"),
                    "{explanation}"
                );
            }
            other => panic!("a cancelled run recovers nothing, got {other:?}"),
        }
    }

    /// During an external write — the receiver's receipt settles the
    /// outcome, and the verdict offers no second write.
    #[test]
    fn the_receivers_receipt_establishes_the_outcome() {
        let write = external_write("publish");
        let ledger = WriterLedger::new();
        let verdict = inspect_external_write(
            &write,
            Some(&receipt("publish", 1, Outcome::Succeeded)),
            None,
            &ledger,
        );
        assert!(
            verdict.established(),
            "a receiver receipt for the same operation and attempt establishes the outcome"
        );
        assert!(
            matches!(verdict, ExternalVerdict::Established { .. }),
            "{verdict:?}"
        );
    }

    /// During an external write — the resulting artifact settles it when no
    /// receiver receipt came back.
    #[test]
    fn the_resulting_artifact_establishes_the_outcome() {
        let write = external_write("publish");
        let ledger = WriterLedger::new();
        let verdict = inspect_external_write(&write, None, Some("published/report-17"), &ledger);
        assert_eq!(
            verdict,
            ExternalVerdict::EstablishedByArtifact {
                operation: "publish".to_string(),
                attempt: 1,
                artifact: "published/report-17".to_string(),
            },
            "the artifact establishes the outcome without a receipt"
        );
    }

    /// During an external write — neither the receipt nor the artifact
    /// establishes the outcome: hold for review instead of repeating. A
    /// receiver receipt marked uncertain does not establish anything either.
    #[test]
    fn an_unestablished_write_holds_for_review() {
        let write = external_write("publish");
        let ledger = WriterLedger::new();
        let verdict = inspect_external_write(&write, None, None, &ledger);
        assert!(
            matches!(verdict, ExternalVerdict::HoldForReview { .. }),
            "no receipt and no artifact must hold for review, got {verdict:?}"
        );
        assert!(
            !verdict.established(),
            "an unestablished write is never treated as settled"
        );
        let uncertain = inspect_external_write(
            &write,
            Some(&receipt("publish", 1, Outcome::Uncertain)),
            None,
            &ledger,
        );
        assert!(
            matches!(uncertain, ExternalVerdict::HoldForReview { .. }),
            "an uncertain receiver receipt establishes nothing, got {uncertain:?}"
        );
        let with_artifact = inspect_external_write(
            &write,
            Some(&receipt("publish", 1, Outcome::Uncertain)),
            Some("published/report-17"),
            &ledger,
        );
        assert!(
            matches!(with_artifact, ExternalVerdict::EstablishedByArtifact { .. }),
            "the artifact still settles what an uncertain receipt cannot, got {with_artifact:?}"
        );
        let alien = inspect_external_write(
            &write,
            Some(&receipt("publish", 2, Outcome::Succeeded)),
            None,
            &ledger,
        );
        assert!(
            matches!(alien, ExternalVerdict::HoldForReview { .. }),
            "another attempt's receipt does not establish this one, got {alien:?}"
        );
        if let ExternalVerdict::HoldForReview { reason, .. } = verdict {
            assert!(
                reason.contains("holding for review"),
                "the hold explains itself: {reason}"
            );
        }
    }

    /// During an external write — an idempotency key that already went out is
    /// never written again: the fixture's fake writer counts one invocation,
    /// then zero duplicates, whatever the host asks.
    #[test]
    fn an_applied_idempotency_key_never_writes_twice() {
        let write = external_write("publish");
        let mut ledger = WriterLedger::new();
        let applications = ledger.entry(write.idempotency_key.clone()).or_insert(0);
        *applications += 1;
        for _ in 0..3 {
            match inspect_external_write(&write, None, None, &ledger) {
                ExternalVerdict::AlreadyApplied {
                    applications,
                    ..
                } => assert_eq!(
                    applications, 1,
                    "zero duplicate writes: the writer ran once"
                ),
                other => panic!("an applied key must not write again, got {other:?}"),
            }
        }
        assert_eq!(
            ledger[&write.idempotency_key],
            1,
            "the ledger still counts one invocation"
        );
        let skipped = Projection::default();
        let verdict = inspect_external_write(&write, None, None, &ledger);
        let mut noted = skipped;
        note_verdict(&mut noted, &verdict);
        assert!(
            matches!(noted.events[0].payload, EventPayload::WriteSkipped { .. }),
            "the skipped write lands in the audit trail: {:?}",
            noted.events[0].payload
        );
    }

    /// After success but before the next step — replaying the committed
    /// receipt commits it and advances once, moving the cursor.
    #[test]
    fn replaying_the_committed_receipt_advances_once() {
        let mut projection = Projection::default();
        projection.header = Some(RunHeader {
            schema_version: 1,
            run: "release-17".to_string(),
            program_digest: "abc".to_string(),
            module_digests: vec![("triage".to_string(), "def".to_string())],
            input_digest: "123".to_string(),
            runtime_version: "test".to_string(),
            budget_profile: "default".to_string(),
            parent: None,
        });
        match replay_committed_receipt(&mut projection, &receipt("inspect", 1, Outcome::Succeeded)) {
            Advance::Advanced { sequence } => {
                assert_eq!(sequence, 2, "receipt commit, then one advance");
                assert_eq!(projection.cursor, sequence, "the cursor follows the advance");
                assert_eq!(projection.receipts.len(), 1);
                assert_eq!(
                    projection.events[0].payload,
                    EventPayload::ReceiptCommitted {
                        operation: "inspect".to_string(),
                        attempt: 1,
                        outcome: Outcome::Succeeded,
                    },
                    "the receipt is committed first"
                );
                assert_eq!(
                    projection.events[1].payload,
                    EventPayload::Advanced {
                        operation: "inspect".to_string()
                    },
                    "then the projection advances once"
                );
                assert_eq!(
                    projection.events[1].causal_parent,
                    Some(projection.events[0].sequence),
                    "the advance names the receipt commit as its causal parent"
                );
                assert_eq!(projection.events[1].payload_version, PAYLOAD_VERSION);
            }
            other => panic!("the first replay advances, got {other:?}"),
        }
    }

    /// After success — a duplicate receipt leaves the projection unchanged:
    /// same events, same receipts, same cursor.
    #[test]
    fn a_duplicate_receipt_leaves_the_projection_unchanged() {
        let mut projection = Projection::default();
        assert_eq!(
            replay_committed_receipt(&mut projection, &receipt("inspect", 1, Outcome::Succeeded)),
            Advance::Advanced { sequence: 2 }
        );
        let before = projection.clone();
        for _ in 0..3 {
            assert_eq!(
                replay_committed_receipt(&mut projection, &receipt("inspect", 1, Outcome::Succeeded)),
                Advance::Duplicate,
                "a duplicate receipt must leave the projection unchanged"
            );
            assert_eq!(
                projection, before,
                "a duplicate receipt must leave the projection unchanged"
            );
        }
        let conflicting = receipt("inspect", 1, Outcome::Failed);
        match replay_committed_receipt(&mut projection, &conflicting) {
            Advance::Conflict {
                committed,
                offered,
            } => {
                assert_eq!(committed.outcome, Outcome::Succeeded);
                assert_eq!(offered.outcome, Outcome::Failed);
            }
            other => panic!("a conflicting receipt is reported, got {other:?}"),
        }
        assert_eq!(
            projection, before,
            "a conflicting receipt must not overwrite a committed outcome"
        );
        // An explicit retry is a different attempt under the same logical
        // operation: it advances again, it is not a duplicate (§06).
        assert_eq!(
            replay_committed_receipt(&mut projection, &receipt("inspect", 2, Outcome::Succeeded)),
            Advance::Advanced { sequence: 4 },
            "a new attempt under the same operation is a fresh receipt"
        );
        assert_eq!(projection.receipts.len(), 2, "both attempts are retained");
    }

    /// The run cursor moves only for durable events: a volatile append
    /// leaves the cursor where the last commit put it (§08 step 3: wake
    /// dependent cells only after the receipt is durable).
    #[test]
    fn the_cursor_moves_only_for_committed_events() {
        let mut projection = Projection::default();
        assert_eq!(
            projection.append(
                EventPayload::Requested {
                    operation: "inspect".to_string(),
                },
                Durability::Committed,
            ),
            1
        );
        assert_eq!(projection.cursor, 1);
        assert_eq!(
            projection.append(
                EventPayload::HeldForReview {
                    operation: "inspect".to_string(),
                    reason: "awaiting review".to_string(),
                },
                Durability::Volatile,
            ),
            2,
            "the sequence is monotonic even for volatile events"
        );
        assert_eq!(
            projection.cursor, 1,
            "a volatile event must not move the cursor"
        );
        assert_eq!(
            projection.events[1].causal_parent,
            Some(1),
            "the causal parent chains every event, committed or not"
        );
    }

    /// After cancellation — late evidence is retained for audit, downstream
    /// dispatch is suppressed and the report explains what already ran. A
    /// duplicate late receipt adds no second audit record.
    #[test]
    fn cancellation_retains_late_evidence_and_explains_what_already_ran() {
        let mut projection = Projection::default();
        assert_eq!(
            replay_committed_receipt(&mut projection, &receipt("inspect", 1, Outcome::Succeeded)),
            Advance::Advanced { sequence: 2 }
        );
        let report = after_cancellation(&mut projection, Some(&receipt("publish", 1, Outcome::Succeeded)));
        assert!(
            report.evidence_retained,
            "late evidence is retained for audit"
        );
        assert!(
            report.dispatch_suppressed,
            "downstream dispatch is suppressed"
        );
        assert!(
            report.explanation.contains("inspect#1 Succeeded")
                && report.explanation.contains("publish#1 Succeeded"),
            "the report explains what already ran: {}",
            report.explanation
        );
        assert!(
            projection.cancelled && projection.downstream_suppressed,
            "the projection itself suppresses further dispatch"
        );
        let events_after_first = projection.events.len();
        let again = after_cancellation(&mut projection, Some(&receipt("publish", 1, Outcome::Succeeded)));
        assert!(
            again.evidence_retained,
            "the evidence is still retained, just not recorded twice"
        );
        assert_eq!(
            projection.events.len(),
            events_after_first,
            "a duplicate late receipt adds no second audit record"
        );
        assert!(
            projection
                .events
                .iter()
                .any(|event| matches!(event.payload, EventPayload::LateEvidenceRetained { .. })),
            "the audit trail names the late evidence"
        );
        assert_eq!(
            projection.receipts.len(),
            2,
            "late evidence is retained, not discarded"
        );
    }

    /// After cancellation — downstream dispatch stays suppressed even with a
    /// fresh current authorization, and a receipt replayed after
    /// cancellation is suppressed rather than advanced.
    #[test]
    fn suppression_survives_a_fresh_authorization() {
        let decision = allowed_decision(2_000);
        let mut projection = Projection::default();
        after_cancellation(&mut projection, None);
        assert!(
            !dispatch_allowed(&projection),
            "a cancelled run dispatches nothing"
        );
        assert_eq!(
            recover_before_dispatch(&decision, &projection, 1_000),
            PreDispatchRecovery::Suppressed {
                explanation: "nothing had run yet".to_string(),
            },
            "even a current authorization cannot revive a cancelled run"
        );
        assert_eq!(
            replay_committed_receipt(&mut projection, &receipt("inspect", 1, Outcome::Succeeded)),
            Advance::Suppressed,
            "a receipt replayed after cancellation must not advance the run"
        );
        assert!(
            projection.receipts.is_empty() && projection.events.is_empty(),
            "the suppressed receipt leaves the projection unchanged"
        );
    }
}
