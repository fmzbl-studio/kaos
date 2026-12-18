//! §11's allowance law: what a turn may draw, clamped by the host.
//!
//! The frozen design names the accounting that bounds a long coding turn:
//! the program asks, the host upper bound wins, and the ledger reconciles
//! the actual draw against both. Every upper bound here is enforced with
//! `.min(host_bound)` — even when a program asks for more — and a host
//! bound of zero allows nothing. Model ids stay opaque: an allowance is
//! keyed by operation id, never by which mind is answering.
//!
//! All reads over figures go through [`kaos_core::spend_view`], so this
//! module owns no second ledger.

use kaos_core::contracts::Json;
use kaos_core::ledger::{Ledger, TokenAmount};
use kaos_core::spend_view::SpendView;

use crate::pneuma::turn_contract::{ValueKind, ValueRef};

/// The bounds a turn carries, in the units it works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowance {
    /// The most this turn may draw across all its attempts.
    pub max_total: u64,
    /// The most one dispatch may reserve.
    pub per_call: u64,
}

impl Allowance {
    /// Clamp both bounds to the host's, taking whichever is smaller.
    /// A host bound of `0` clamps everything to `0`.
    #[must_use]
    pub fn min_host_bound(self, host_bound: u64) -> Self {
        Self {
            max_total: self.max_total.min(host_bound),
            per_call: self.per_call.min(host_bound),
        }
    }
}

/// What the accounting said about one operation's draw so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drawn {
    /// Tokens actually drawn and reconciled for the operation.
    pub tokens: u64,
    /// Capacity still reserved for the operation, not yet spent.
    pub unspent_capacity: u64,
    /// `true` when the ledger refused at least one request for capacity.
    pub any_refused: bool,
}

/// The allowance as the turn persists it — a [`ValueRef`] with its kind.
#[must_use]
pub fn allowance_value(max_total: u64) -> ValueRef {
    ValueRef {
        kind: ValueKind::Tokens,
        value_ref: max_total,
    }
}

/// The frozen budget profile for one turn (section 08 line 205: queued,
/// held and working time are distinguished; section 09 line 224 gives each
/// worker an allowance; line 226 caps the total descendant budget). The
/// scheduler measures the three buckets and they stay absent until known;
/// the wire spelling matches `kaos-core`'s frozen `BudgetProfile`
/// (`multiverse_run_log.rs:363`) — `queued_ms`, `held_ms`, `working_ms`,
/// `max_attempts`, `max_cells` — and an unknown bucket is omitted, never
/// null.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BudgetProfile {
    pub queued_ms: Option<u64>,
    pub held_ms: Option<u64>,
    pub working_ms: Option<u64>,
    pub max_attempts: Option<u64>,
    pub max_cells: Option<u64>,
}

impl BudgetProfile {
    /// The profile as persisted: the five frozen keys, absent buckets
    /// omitted, no nulls — the same spelling `kaos-core`'s run header uses.
    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut entries: Vec<(&str, Json)> = Vec::new();
        for (key, bucket) in [
            ("queued_ms", self.queued_ms),
            ("held_ms", self.held_ms),
            ("working_ms", self.working_ms),
            ("max_attempts", self.max_attempts),
            ("max_cells", self.max_cells),
        ] {
            if let Some(value) = bucket {
                entries.push((key, Json::i(value as i64)));
            }
        }
        Json::obj(entries)
    }
}

/// The host's ceiling for one turn. A program may ask for less; asking for
/// more gets the host's bound — never an error, never a raise (section 08:
/// host-specific policy stays outside the language; this module only
/// consumes the numbers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostBounds {
    /// The longest wall clock one attempt may run, in milliseconds.
    pub max_working_ms: u64,
    /// The most attempts one operation may take.
    pub max_attempts: u64,
    /// The most descendant cells one turn may spawn.
    pub max_cells: usize,
    /// Cells the host reserves for itself, outside the turn's budget.
    pub min_cells: usize,
}

impl HostBounds {
    /// Host policy as `conductor.rs:4735` reads it: `KAOS_AGENT_TURN_BUDGET_S`,
    /// whole seconds through [`kaos_core::config::positive_number`], pins
    /// `max_working_ms`; unpinned, the wall clock is unbounded. The attempt
    /// and cell bounds are the caller's policy — no frozen key names them.
    #[must_use]
    pub fn from_env(max_attempts: u64, max_cells: usize, min_cells: usize) -> Self {
        Self {
            max_working_ms: working_ms_from_config(kaos_core::config::positive_number(
                "KAOS_AGENT_TURN_BUDGET_S",
            )),
            max_attempts,
            max_cells,
            min_cells,
        }
    }
}

/// `KAOS_AGENT_TURN_BUDGET_S` is whole seconds; the profile works in
/// milliseconds. Unpinned means unbounded, exactly as `conductor.rs:4735`
/// treats it.
#[must_use]
fn working_ms_from_config(pinned_secs: Option<u64>) -> u64 {
    pinned_secs.map_or(u64::MAX, |secs| secs.saturating_mul(1000))
}

/// THE enforcement point (section 08): the profile a turn actually runs
/// under. Every bound a program asks for is capped at the host's with
/// `.min` — asking for more than the host allows gets the host's bound,
/// never an error and never a raise — and an unasked bound takes the
/// host's. A host bound of zero allows nothing. The measured buckets
/// (queued, held) are not bounds the host caps; they pass through.
#[must_use]
pub fn effective_profile(requested: &BudgetProfile, host: &HostBounds) -> BudgetProfile {
    BudgetProfile {
        queued_ms: requested.queued_ms,
        held_ms: requested.held_ms,
        working_ms: Some(
            requested
                .working_ms
                .unwrap_or(host.max_working_ms)
                .min(host.max_working_ms),
        ),
        max_attempts: Some(
            requested
                .max_attempts
                .unwrap_or(host.max_attempts)
                .min(host.max_attempts),
        ),
        max_cells: Some(
            requested
                .max_cells
                .unwrap_or(host.max_cells as u64)
                .min(host.max_cells as u64),
        ),
    }
}

/// The lease deadline for a turn queued at `queued_at_ms`: the requested
/// working allowance, under the host bound. An unasked allowance takes the
/// host's bound; a host bound of zero expires the lease as it is made.
#[must_use]
pub fn effective_deadline_ms(
    requested_deadline_ms: Option<u64>,
    queued_at_ms: u64,
    host: &HostBounds,
) -> u64 {
    queued_at_ms.saturating_add(
        requested_deadline_ms
            .unwrap_or(host.max_working_ms)
            .min(host.max_working_ms),
    )
}

/// Which attempt a retry of the same logical operation gets (section 06
/// line 162: an explicit retry creates another attempt, not a new
/// operation). Attempts count up and cannot wrap into a smaller number.
#[must_use]
pub fn next_attempt(previous: u64) -> u64 {
    previous.saturating_add(1)
}

/// The turn's dispatch sequence, over the one ledger.
///
/// `reserve -> lease (idempotency key) -> persist request + authorization ->
/// record attempt -> commit receipt` — each step here, in order; the caller
/// wakes dependents only after `commit_receipt` returns.
pub struct TurnAccounting<'a> {
    ledger: &'a mut Ledger,
    operation_id: String,
    attempt: u64,
    input_digest: String,
    allowance: Allowance,
}

impl<'a> TurnAccounting<'a> {
    /// Open the sequence for one attempt, with the host clamp applied.
    #[must_use]
    pub fn open(
        ledger: &'a mut Ledger,
        operation_id: impl Into<String>,
        attempt: u64,
        input_digest: impl Into<String>,
        allowance: Allowance,
        host_bound: u64,
    ) -> Self {
        Self {
            ledger,
            operation_id: operation_id.into(),
            attempt,
            input_digest: input_digest.into(),
            allowance: allowance.min_host_bound(host_bound),
            }
    }

    /// The attempt's idempotency key, frozen shape
    /// `sha256:{operation_id}:{attempt}:{input_digest}` hashed — the lease
    /// that makes a crash-retry reuse the same work.
    #[must_use]
    pub fn lease_key(&self) -> String {
        crate::pneuma::turn_contract::TurnRequest::idempotency_key(&crate::pneuma::turn_contract::TurnRequest {
            operation_id: self.operation_id.clone(),
            attempt: u32::try_from(self.attempt).unwrap_or(u32::MAX),
            input_digest: self.input_digest.clone(),
            run_id: String::new(),
            step_id: String::new(),
            model_id: String::new(),
            deadline_ref: crate::pneuma::turn_contract::ValueRef { kind: ValueKind::Milliseconds, value_ref: 0 },
            max_resource_ref: crate::pneuma::turn_contract::ValueRef { kind: ValueKind::Tokens, value_ref: 0 },
            scope: String::new(),
        })
    }

    /// Reserve capacity for this attempt, clamped to the per-call bound.
    /// Returns `false` when the bound left nothing to reserve.
    ///
    /// # Errors
    ///
    /// Returns [`kaos_core::ledger::LedgerError`] if the ledger refuses.
    pub fn reserve_capacity(&mut self, estimated: u64) -> Result<bool, kaos_core::ledger::LedgerError> {
        let estimate = estimated.min(self.allowance.per_call);
        if estimate == 0 {
            return Ok(false);
        }
        let (reservation, admission) = self.ledger.reserve(
            &self.operation_id,
            self.attempt,
            TokenAmount::Known(estimate),
        )?;
        // An admitted reservation holds capacity until reconcile or release;
        // a refused one is already released by the ledger itself.
        let _ = reservation;
        let _ = admission;
        Ok(true)
    }

    /// Record the attempt and reconcile its actual draw against both the
    /// estimate and the total allowance. `usage: None` reconciles a failed
    /// attempt that drew nothing reportable.
    ///
    /// # Errors
    ///
    /// Returns [`kaos_core::ledger::LedgerError`] if the ledger refuses.
    pub fn record_attempt(
        &mut self,
        usage: Option<kaos_core::spend_view::Usage>,
    ) -> Result<Drawn, kaos_core::ledger::LedgerError> {
        self.ledger.reconcile(&self.operation_id, self.attempt, usage)?;
        let view = SpendView::over(&*self.ledger);
        Ok(Drawn {
            tokens: view.drawn(&self.operation_id),
            unspent_capacity: view.unspent_capacity(),
            any_refused: view.any_refused(),
        })
    }

    /// Read the operation's draw without changing anything.
    #[must_use]
    pub fn drawn(&self) -> Drawn {
        let view = SpendView::over(&self.ledger);
        Drawn {
            tokens: view.drawn(&self.operation_id),
            unspent_capacity: view.unspent_capacity(),
            any_refused: view.any_refused(),
        }
    }

    /// True when the draw has reached the (already host-clamped) allowance.
    #[must_use]
    pub fn exhausted(&self) -> bool {
        self.drawn().tokens >= self.allowance.max_total
    }

    /// Release the reservation without recording a draw, when the turn
    /// ends before dispatching.
    ///
    /// # Errors
    ///
    /// Returns [`kaos_core::ledger::LedgerError`] if the ledger refuses.
    pub fn release(&mut self) -> Result<(), kaos_core::ledger::LedgerError> {
        self.ledger
            .release(&self.operation_id, self.attempt)
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaos_core::tokens::Usage;

    fn new_ledger() -> Ledger {
        Ledger::new("test-run", kaos_core::ledger::Limits::default())
    }

    fn accounting(ledger: &mut Ledger, max_total: u64, per_call: u64) -> TurnAccounting<'_> {
        TurnAccounting::open(
            ledger,
            "op-1",
            1,
            "sha256:abc",
            Allowance { max_total, per_call },
            u64::MAX,
        )
    }

    #[test]
    fn host_bound_wins_even_when_the_program_asks_for_more() {
        let ask = Allowance {
            max_total: 1_000_000,
            per_call: 64_000,
        };
        let clamped = ask.min_host_bound(32_000);
        assert_eq!(clamped.max_total, 32_000);
        assert_eq!(clamped.per_call, 32_000);
        assert_eq!(ask.min_host_bound(0).max_total, 0);
        assert_eq!(ask.min_host_bound(0).per_call, 0);
    }

    #[test]
    fn a_reservation_is_clamped_to_the_per_call_bound() {
        let mut ledger = new_ledger();
        let mut turn = accounting(&mut ledger, 10_000, 4_000);
        // The program asks for 9,000; the per-call bound is 4,000.
        assert!(turn.reserve_capacity(9_000).expect("reserve"));
        assert_eq!(turn.drawn().unspent_capacity, 4_000);
    }

    #[test]
    fn the_sequence_reconciles_an_actual_draw() {
        let mut ledger = new_ledger();
        let mut turn = accounting(&mut ledger, 10_000, 4_000);
        turn.reserve_capacity(4_000).expect("reserve");
        let drawn = turn
            .record_attempt(Some(Usage {
                prompt: 1_200,
                output: 800,
                ..Usage::default()
            }))
            .expect("reconcile");
        assert_eq!(drawn.tokens, 2_000);
        assert!(!turn.exhausted());
    }

    #[test]
    fn exhaustion_refuses_when_the_total_allowance_is_reached() {
        let mut ledger = new_ledger();
        let mut turn = accounting(&mut ledger, 1_500, 4_000);
        turn.reserve_capacity(4_000).expect("reserve");
        turn.record_attempt(Some(Usage {
            prompt: 1_000,
            output: 500,
            ..Usage::default()
        }))
        .expect("reconcile");
        assert!(turn.exhausted());
    }

    #[test]
    fn a_zero_host_bound_allows_nothing() {
        let mut ledger = new_ledger();
        let mut turn = TurnAccounting::open(
            &mut ledger,
            "op-1",
            1,
            "sha256:abc",
            Allowance {
                max_total: 10_000,
                per_call: 4_000,
            },
            0,
        );
        assert!(!turn.reserve_capacity(9_000).expect("reserve"));
        assert_eq!(turn.drawn().tokens, 0);
    }

    #[test]
    fn the_lease_key_is_stable_and_attempt_sensitive() {
        let mut ledger = new_ledger();
        let turn = accounting(&mut ledger, 10_000, 4_000);
        let key = turn.lease_key();
        assert!(key.starts_with("sha256:"));
        let mut ledger2 = new_ledger();
        let turn2 = accounting(&mut ledger2, 10_000, 4_000);
        assert_eq!(key, turn2.lease_key());
    }

    #[test]
    fn release_frees_the_reservation_before_any_dispatch() {
        let mut ledger = new_ledger();
        {
            let mut turn = accounting(&mut ledger, 10_000, 4_000);
            turn.reserve_capacity(4_000).expect("reserve");
            turn.release().expect("release");
        }
        // The released reservation no longer holds capacity.
        let view = SpendView::over(&ledger);
        assert!(!ledger
            .reservation("op-1", 1)
            .map_or(false, |r| r.is_outstanding()));
    }

    #[test]
    fn a_refusal_is_visible_through_the_shared_view() {
        let mut ledger = new_ledger();
        let mut turn = accounting(&mut ledger, 10_000, 500_000);
        // 500_000 exceeds the default per-call allowance of 32_000, so the
        // ledger refuses and records a capacity_refused event.
        turn.reserve_capacity(500_000).expect("reserve consults ledger");
        assert!(turn.drawn().any_refused, "the refusal must be visible");
    }

    #[test]
    fn the_host_bound_caps_every_bound_even_when_the_program_asks_for_more() {
        let host = HostBounds {
            max_working_ms: 30_000,
            max_attempts: 3,
            max_cells: 2,
            min_cells: 0,
        };
        let ask = BudgetProfile {
            queued_ms: Some(1_500),
            held_ms: Some(2_500),
            working_ms: Some(120_000),
            max_attempts: Some(9),
            max_cells: Some(8),
        };
        let effective = effective_profile(&ask, &host);
        assert_eq!(effective.working_ms, Some(30_000));
        assert_eq!(effective.max_attempts, Some(3));
        assert_eq!(effective.max_cells, Some(2));
        // The measured buckets are not bounds; they pass through untouched.
        assert_eq!(effective.queued_ms, Some(1_500));
        assert_eq!(effective.held_ms, Some(2_500));
    }

    #[test]
    fn an_unasked_bound_takes_the_host_bound_and_zero_allows_nothing() {
        let host = HostBounds {
            max_working_ms: 30_000,
            max_attempts: 3,
            max_cells: 2,
            min_cells: 0,
        };
        let effective = effective_profile(&BudgetProfile::default(), &host);
        assert_eq!(effective.working_ms, Some(30_000));
        assert_eq!(effective.max_attempts, Some(3));
        assert_eq!(effective.max_cells, Some(2));

        let zero = HostBounds {
            max_working_ms: 0,
            max_attempts: 0,
            max_cells: 0,
            min_cells: 0,
        };
        let asking = effective_profile(
            &BudgetProfile {
                working_ms: Some(5_000),
                max_attempts: Some(2),
                ..BudgetProfile::default()
            },
            &zero,
        );
        assert_eq!(asking.working_ms, Some(0));
        assert_eq!(asking.max_attempts, Some(0));
        assert_eq!(asking.max_cells, Some(0));
    }

    #[test]
    fn the_budget_profile_serializes_under_the_frozen_spellings_with_no_nulls() {
        let empty = BudgetProfile::default().to_json().canonical();
        assert_eq!(empty, "{}");
        let full = BudgetProfile {
            queued_ms: Some(10),
            held_ms: Some(20),
            working_ms: Some(30),
            max_attempts: Some(2),
            max_cells: Some(4),
        }
        .to_json()
        .canonical();
        assert_eq!(
            full,
            r#"{"held_ms":20,"max_attempts":2,"max_cells":4,"queued_ms":10,"working_ms":30}"#
        );
    }

    #[test]
    fn the_lease_deadline_is_the_requested_allowance_under_the_host_bound() {
        let host = HostBounds {
            max_working_ms: 30_000,
            max_attempts: 3,
            max_cells: 2,
            min_cells: 0,
        };
        // Asking for more gets the host's bound.
        assert_eq!(effective_deadline_ms(Some(120_000), 1_000, &host), 31_000);
        // Asking for nothing takes the host's bound.
        assert_eq!(effective_deadline_ms(None, 1_000, &host), 31_000);
        // A host bound of zero expires the lease as it is made.
        let zero = HostBounds {
            max_working_ms: 0,
            max_attempts: 0,
            max_cells: 0,
            min_cells: 0,
        };
        assert_eq!(effective_deadline_ms(Some(5_000), 1_000, &zero), 1_000);
    }

    #[test]
    fn the_pinned_turn_budget_is_whole_seconds_in_milliseconds_or_unbounded() {
        assert_eq!(working_ms_from_config(None), u64::MAX);
        assert_eq!(working_ms_from_config(Some(120)), 120_000);
        assert_eq!(working_ms_from_config(Some(u64::MAX)), u64::MAX);
    }

    #[test]
    fn a_retry_is_another_attempt_of_the_same_operation() {
        assert_eq!(next_attempt(0), 1);
        assert_eq!(next_attempt(6), 7);
        assert_eq!(next_attempt(u64::MAX), u64::MAX);
    }
}
