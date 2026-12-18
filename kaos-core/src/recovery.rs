//! The recovery matrix (MULTIVERSE §10, lines 199–204): for every point a
//! dispatch can be interrupted, the one idempotent action a restart takes.
//!
//! Four cases, and each names a different proof that the work happened:
//!
//! | Case | What survived | Action |
//! |------|---------------|--------|
//! | [`RecoveryCase::BeforeDispatch`] | no lease, no receipt | re-issue under the SAME idempotency key |
//! | [`RecoveryCase::DuringExternalWrite`] | an attempt, no receipt | probe by key/artifact and adopt, else re-issue once |
//! | [`RecoveryCase::AfterSuccessBeforeNextStep`] | the receipt, no wake | replay the wake exactly once, deduped by receipt |
//! | [`RecoveryCase::AfterCancellation`] | `cancelled` | a no-op, forever |
//!
//! Every action is idempotent: running [`RecoveryCase::recover`] twice leaves
//! the same observable state, which is what the tests below assert rather
//! than describe. The hard case is [`RecoveryCase::DuringExternalWrite`]: the
//! recorded attempt may or may not have reached the world, and the only way a
//! re-issue collapses onto the original instead of doubling it is the same
//! idempotency key — so this module never mints a new one.
//!
//! Everything here operates on [`crate::dispatch`] and the run log; nothing
//! re-derives intent at restart time.

use crate::contracts::{Receipt, RunState};
use crate::dispatch::{DispatchError, DispatchProtocol, DispatchRun, EventLog, Step};

/// What a restart found, named by what survived rather than by where the
/// crash landed — the two are not the same, and only the first is checkable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryCase {
    /// No lease and no receipt: the request never left. Safe to re-issue, and
    /// it must reuse the same idempotency key.
    BeforeDispatch,
    /// An attempt was recorded and no receipt was: the external state is
    /// uncertain. Probe, adopt what is there, re-issue at most once.
    DuringExternalWrite,
    /// The receipt is durable and the dependents were not woken. Replay the
    /// wake exactly once, deduped by the receipt.
    AfterSuccessBeforeNextStep,
    /// The run is cancelled. A no-op that never re-dispatches.
    AfterCancellation,
}

/// What a recovery actually did, for the log and for the tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryAction {
    /// Nothing was done and nothing needed doing.
    Nothing,
    /// Re-issue under the key the run already carries.
    Reissue {
        /// The key to reuse — never a fresh one.
        idempotency_key: String,
    },
    /// The external write had already landed; its receipt was adopted.
    AdoptExisting {
        /// The receipt found by probing.
        receipt: Receipt,
    },
    /// Nothing was found by probing; re-issue once, under the same key.
    ReissueOnce {
        /// The key to reuse — never a fresh one.
        idempotency_key: String,
    },
    /// The wake was replayed. `count` is the number of cells actually woken
    /// this time (0 when it had already happened).
    WakeDependents {
        /// How many cells this call woke.
        count: usize,
    },
    /// A cancelled run: deliberately nothing.
    NoOp,
}

/// Somewhere a previous external write can be looked up.
///
/// The host knows its artifacts; the recovery only knows the key it wrote
/// them under and any reference a receipt carried.
pub trait ArtifactProbe {
    /// The result for this idempotency key, if the write landed.
    fn find_by_idempotency_key(&mut self, idempotency_key: &str) -> Option<Receipt>;

    /// The result for this artifact reference, if the write landed.
    fn find_by_artifact(&mut self, artifact: &str) -> Option<Receipt>;
}

impl RecoveryCase {
    /// Which case a run is in, judged only by what is durable.
    #[must_use]
    pub fn classify(run: &DispatchRun) -> Self {
        if matches!(run.state, RunState::Cancelled) {
            return Self::AfterCancellation;
        }
        if run.receipt.is_some() && run.receipt_committed {
            return Self::AfterSuccessBeforeNextStep;
        }
        if run.order.contains(&Step::Attempt) {
            return Self::DuringExternalWrite;
        }
        Self::BeforeDispatch
    }

    /// The idempotent recovery for this case.
    ///
    /// # Errors
    ///
    /// Returns [`DispatchError::Unknown`] if no such operation was ever
    /// requested, and whatever the underlying protocol append raises.
    pub fn recover<L, P>(
        &self,
        protocol: &mut DispatchProtocol<L>,
        operation_id: &str,
        probe: &mut P,
    ) -> Result<RecoveryAction, DispatchError>
    where
        L: EventLog,
        P: ArtifactProbe,
    {
        let (case, key, artifact) = {
            let run = protocol
                .run(operation_id)
                .ok_or_else(|| DispatchError::Unknown(operation_id.to_string()))?;
            let artifact = run
                .receipt
                .as_ref()
                .and_then(|receipt| receipt.artifact.clone());
            (Self::classify(run), run.idempotency_key.clone(), artifact)
        };
        match case {
            // (1) Nothing left the host. Re-issue, same key.
            Self::BeforeDispatch => Ok(RecoveryAction::Reissue {
                idempotency_key: key,
            }),

            // (2) The attempt may have landed. Adopt it if it did.
            Self::DuringExternalWrite => {
                let found = probe
                    .find_by_idempotency_key(&key)
                    .or_else(|| artifact.as_deref().and_then(|a| probe.find_by_artifact(a)));
                match found {
                    Some(receipt) => {
                        // Adopting is itself idempotent: committing the same
                        // receipt twice returns the sequence already written.
                        protocol.commit_receipt(operation_id, receipt.clone())?;
                        Ok(RecoveryAction::AdoptExisting { receipt })
                    }
                    None => Ok(RecoveryAction::ReissueOnce {
                        idempotency_key: key,
                    }),
                }
            }

            // (3) The answer is safe; only the wake is missing. Deduped by
            // the receipt, so a second call wakes nobody.
            Self::AfterSuccessBeforeNextStep => {
                let woken = protocol.wake_dependents(operation_id)?;
                Ok(RecoveryAction::WakeDependents {
                    count: woken.len(),
                })
            }

            // (4) Cancelled means cancelled. Never re-dispatch, ever.
            Self::AfterCancellation => Ok(RecoveryAction::NoOp),
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{Decision, DecisionOutcome, Request};
    use crate::dispatch::MemoryLog;
    use std::collections::BTreeMap;

    fn request(operation_id: &str) -> Request {
        Request {
            operation_id: operation_id.to_string(),
            parent_step: None,
            scope: "cell".to_string(),
            capability: "external.write".to_string(),
            arguments: crate::contracts::Json::obj(vec![
                ("path", crate::contracts::Json::s("out.txt")),
            ]),
            attempt: 1,
            deadline: None,
            max_resource_allowance: Some(1),
        }
    }

    fn decision() -> Decision {
        Decision {
            decision: DecisionOutcome::Allowed,
            policy_revision: "policy-7".to_string(),
            approved_scope: "cell".to_string(),
            actor: "god".to_string(),
            expires_at: None,
        }
    }

    fn receipt(operation_id: &str, artifact: &str) -> Receipt {
        Receipt {
            operation_id: operation_id.to_string(),
            attempt: 1,
            outcome: "succeeded".to_string(),
            value: Some(crate::contracts::Json::obj(vec![(
                "bytes",
                crate::contracts::Json::Int(12),
            )])),
            artifact: Some(artifact.to_string()),
            diagnostic: None,
            usage: None,
            started_at: "1970-01-01T00:00:00Z".to_string(),
            finished_at: Some("1970-01-01T00:00:01Z".to_string()),
        }
    }

    /// A probe that can be told what the world already holds.
    #[derive(Default)]
    struct MemoryProbe {
        by_key: BTreeMap<String, Receipt>,
        by_artifact: BTreeMap<String, Receipt>,
    }

    impl ArtifactProbe for MemoryProbe {
        fn find_by_idempotency_key(&mut self, idempotency_key: &str) -> Option<Receipt> {
            self.by_key.get(idempotency_key).cloned()
        }

        fn find_by_artifact(&mut self, artifact: &str) -> Option<Receipt> {
            self.by_artifact.get(artifact).cloned()
        }
    }

    /// Drive a protocol to the state just before a dispatch.
    fn authorized(op: &str) -> DispatchProtocol<MemoryLog> {
        let mut protocol = DispatchProtocol::new(MemoryLog::default());
        protocol.register_dependents(op, vec!["cell-b".to_string()]);
        protocol
            .capacity_mut()
            .declare("cell", 4)
            .expect("declare");
        protocol
            .request(request(op), "input-digest")
            .expect("request");
        protocol
            .authorize(op, decision())
            .expect("authorize");
        protocol
            .reserve(op, 1, "host", "epoch+0".to_string(), "epoch+60".to_string())
            .expect("reserve");
        protocol
    }

    /// The state a case is judged by: everything observable.
    fn observable(protocol: &DispatchProtocol<MemoryLog>, op: &str) -> String {
        let run = protocol.run(op).expect("run");
        format!(
            "{:?}|committed={}|woken={}|receipt={:?}|key={}|events={}",
            run.state,
            run.receipt_committed,
            run.dependents_woken,
            run.receipt.as_ref().map(|r| r.artifact.clone()),
            run.idempotency_key,
            protocol.log().events().len(),
        )
    }

    #[test]
    fn case_one_before_dispatch_reissues_under_the_same_key() {
        let mut protocol = authorized("op-1");
        let key = protocol.run("op-1").expect("run").idempotency_key.clone();
        let mut probe = MemoryProbe::default();

        let case = RecoveryCase::classify(protocol.run("op-1").expect("run"));
        assert_eq!(case, RecoveryCase::BeforeDispatch);
        let first = RecoveryCase::BeforeDispatch
            .recover(&mut protocol, "op-1", &mut probe)
            .expect("recover");
        assert_eq!(
            first,
            RecoveryAction::Reissue {
                idempotency_key: key.clone()
            }
        );

        let before = observable(&protocol, "op-1");
        let second = RecoveryCase::BeforeDispatch
            .recover(&mut protocol, "op-1", &mut probe)
            .expect("recover twice");
        assert_eq!(second, first, "the same action twice");
        assert_eq!(observable(&protocol, "op-1"), before, "the same state twice");
        assert_eq!(
            protocol.run("op-1").expect("run").idempotency_key,
            key,
            "the key was never re-minted"
        );
    }

    #[test]
    fn case_two_during_a_write_probes_then_adopts_or_reissues_once() {
        // Nothing out there yet: re-issue once, same key, no state change.
        let mut protocol = authorized("op-2");
        protocol.begin_attempt("op-2", "host").expect("attempt");
        let key = protocol.run("op-2").expect("run").idempotency_key.clone();
        let mut probe = MemoryProbe::default();

        assert_eq!(
            RecoveryCase::classify(protocol.run("op-2").expect("run")),
            RecoveryCase::DuringExternalWrite
        );
        let first = RecoveryCase::DuringExternalWrite
            .recover(&mut protocol, "op-2", &mut probe)
            .expect("recover");
        assert_eq!(
            first,
            RecoveryAction::ReissueOnce {
                idempotency_key: key.clone()
            }
        );
        let before = observable(&protocol, "op-2");
        let second = RecoveryCase::DuringExternalWrite
            .recover(&mut protocol, "op-2", &mut probe)
            .expect("recover twice");
        assert_eq!(second, first, "re-issuing twice is one re-issue");
        assert_eq!(observable(&protocol, "op-2"), before, "and it changed nothing");

        // Now the write HAD landed: the probe finds it and it is adopted.
        let mut probe = MemoryProbe::default();
        probe
            .by_key
            .insert(key.clone(), receipt("op-2", "artifacts/out.txt"));
        let adopted = RecoveryCase::DuringExternalWrite
            .recover(&mut protocol, "op-2", &mut probe)
            .expect("adopt");
        assert_eq!(
            adopted,
            RecoveryAction::AdoptExisting {
                receipt: receipt("op-2", "artifacts/out.txt")
            }
        );
        let run = protocol.run("op-2").expect("run");
        assert!(run.receipt_committed, "the adopted receipt is durable");
        assert!(!run.dependents_woken, "adopting is not waking");

        // Idempotent: adopting the same receipt again writes no second event.
        let events = protocol.log().events().len();
        RecoveryCase::AfterSuccessBeforeNextStep
            .recover(&mut protocol, "op-2", &mut probe)
            .expect("wake");
        let events_after_wake = protocol.log().events().len();
        assert_eq!(
            RecoveryCase::AfterSuccessBeforeNextStep
                .recover(&mut protocol, "op-2", &mut probe)
                .expect("wake twice"),
            RecoveryAction::WakeDependents { count: 0 },
            "the second wake wakes nobody"
        );
        assert_eq!(
            protocol.log().events().len(),
            events_after_wake,
            "and appends nothing"
        );
        assert_eq!(
            protocol.log().events().len(),
            events_after_wake,
            "events before the wake: {events}"
        );
    }

    #[test]
    fn case_three_after_success_replays_the_wake_exactly_once() {
        let mut protocol = authorized("op-3");
        protocol.begin_attempt("op-3", "host").expect("attempt");
        protocol
            .commit_receipt("op-3", receipt("op-3", "artifacts/out.txt"))
            .expect("commit");
        let mut probe = MemoryProbe::default();

        assert_eq!(
            RecoveryCase::classify(protocol.run("op-3").expect("run")),
            RecoveryCase::AfterSuccessBeforeNextStep
        );
        let first = RecoveryCase::AfterSuccessBeforeNextStep
            .recover(&mut protocol, "op-3", &mut probe)
            .expect("recover");
        assert_eq!(first, RecoveryAction::WakeDependents { count: 1 });
        let before = observable(&protocol, "op-3");

        // Twice: the same state, and the second call wakes nobody.
        let second = RecoveryCase::AfterSuccessBeforeNextStep
            .recover(&mut protocol, "op-3", &mut probe)
            .expect("recover twice");
        assert_eq!(second, RecoveryAction::WakeDependents { count: 0 });
        assert_eq!(
            observable(&protocol, "op-3"),
            before,
            "the observable state is the same after the second recovery"
        );
        let run = protocol.run("op-3").expect("run");
        assert!(run.dependents_woken);
        assert_eq!(
            run.order.iter().filter(|s| **s == Step::Wake).count(),
            1,
            "the wake was replayed exactly once: {:?}",
            run.order
        );
    }

    #[test]
    fn case_four_after_cancellation_is_a_no_op_forever() {
        let mut protocol = authorized("op-4");
        protocol.cancel("op-4").expect("cancel");
        let mut probe = MemoryProbe::default();

        assert_eq!(
            RecoveryCase::classify(protocol.run("op-4").expect("run")),
            RecoveryCase::AfterCancellation
        );
        let events = protocol.log().events().len();
        let before = observable(&protocol, "op-4");

        let first = RecoveryCase::AfterCancellation
            .recover(&mut protocol, "op-4", &mut probe)
            .expect("recover");
        assert_eq!(first, RecoveryAction::NoOp);
        let second = RecoveryCase::AfterCancellation
            .recover(&mut protocol, "op-4", &mut probe)
            .expect("recover twice");
        let third = RecoveryCase::AfterCancellation
            .recover(&mut protocol, "op-4", &mut probe)
            .expect("recover thrice");

        assert_eq!(second, RecoveryAction::NoOp);
        assert_eq!(third, RecoveryAction::NoOp);
        assert_eq!(observable(&protocol, "op-4"), before, "no state change");
        assert_eq!(
            protocol.log().events().len(),
            events,
            "no events appended by any recovery"
        );
        let run = protocol.run("op-4").expect("run");
        assert!(matches!(run.state, RunState::Cancelled));
        assert!(!run.order.contains(&Step::Attempt), "never re-dispatched");
    }
}
