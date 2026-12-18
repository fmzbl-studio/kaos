//! Token ledger and cost controls (Multiverse plan section 11, L212–L271).
//!
//! The one thing this module is NOT is a second accounting system. The crate
//! already counts tokens twice over, and both are authoritative:
//!
//! * [`crate::tokens::Usage`] is the measured shape of a model call —
//!   `prompt`, `output`, `cached`, `written`, `calls`.
//! * [`crate::run_model::TokenLedger`] folds those into a running total for a
//!   run (`total`, `last_step`, `checkpoints`, `saw_reported`).
//!
//! What neither does is decide *before* a call whether there is capacity left
//! to make it, and neither keeps the difference between what was reserved and
//! what was actually spent. That decision is this ledger's whole job:
//!
//! 1. **Reserve before dispatch.** [`Ledger::reserve`] takes an estimate and
//!    records the capacity it will hold as an [`Event`], *then* returns. The
//!    caller dispatches only after it returns `Ok`. A call that is refused is
//!    a call whose provider was never asked.
//! 2. **Reconcile on completion.** [`Ledger::reconcile`] replaces the estimate
//!    with the receipt's own numbers and releases the surplus. Capacity that
//!    was reserved and not spent must come back, or the ledger bleeds a little
//!    on every call and refuses work the run could afford.
//! 3. **Unknown stays unknown.** A provider that reports nothing is not a
//!    provider that spent nothing. [`TokenAmount::Unknown`] is a first-class
//!    variant and is never coerced to `0`; the two are different claims and
//!    this module refuses to make the false one. This mirrors
//!    [`TokenLedger::saw_reported`](crate::run_model::TokenLedger), which
//!    exists for exactly the same reason.
//! 4. **Fresh input = input − cached**, **total = input + output** — the two
//!    derived figures every cost decision is made from.
//!
//! ## Field mapping onto `run_model::TokenLedger`
//!
//! Where `run_model` has a name, this module uses that name and that meaning.
//! Nothing is renamed and nothing is re-derived differently.
//!
//! | `ledger.rs` | `run_model::TokenLedger` / `tokens::Usage` | meaning |
//! |---|---|---|
//! | [`Ledger::usage`] | `TokenLedger::total` | every reconciled call, summed |
//! | [`Ledger::observe`] | `TokenLedger::observe` | fold a `Usage` into the total |
//! | `Usage::prompt` | `Usage::prompt` | input tokens, cache included |
//! | `Usage::output` | `Usage::output` | generated tokens |
//! | `Usage::cached` | `Usage::cached` | the subset of `prompt` served from cache |
//! | [`fresh_input`] | `Usage::billed().saturating_sub(output)` | `prompt − cached` |
//! | [`total`] | `Usage::total()` | `prompt + output` |
//! | [`Ledger::unknown_reconciliations`] | `TokenLedger::estimating` | "we do not know" is visible |
//!
//! `Usage::billed()` is the combined legacy metric — uncached input *plus*
//! output. It is deliberately NOT [`total`], which includes cached input:
//! cached tokens were still read by the model, so they belong in the context
//! figure, and they were still bought, just cheaply, so they belong in the
//! cost figure too. [`fresh_input`] is the piece that is new work.
//!
//! std-only, like the rest of the crate.

use crate::contracts::{
    Durability, Event, Json, Request, SCHEMA_VERSION,
};
use crate::tokens::Usage;
use std::collections::BTreeMap;

/// A token quantity that is allowed to be unknown.
///
/// This type exists because `0` is a measurement and "nobody told us" is not.
/// Modelling the second as the first is how a run reports a cheap afternoon
/// and then cannot explain its bill: every unmetered call contributes an
/// honest-looking zero. There is deliberately no `unwrap_or(0)` and no
/// `Default` giving `Known(0)` — a caller that wants a number must say what it
/// wants to do when there is not one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TokenAmount {
    /// A measured quantity. `Known(0)` is a real, measured zero.
    Known(u64),
    /// No measurement exists. Distinct from `Known(0)` in every comparison.
    #[default]
    Unknown,
}

impl TokenAmount {
    /// The number, if there is one. `None` means unknown, never zero.
    #[must_use]
    pub const fn known(self) -> Option<u64> {
        match self {
            Self::Known(n) => Some(n),
            Self::Unknown => None,
        }
    }

    /// Whether this is an absence of measurement rather than a zero.
    #[must_use]
    pub const fn is_unknown(self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// Whether this is a measured zero, which is not the same as unknown.
    #[must_use]
    pub const fn is_measured_zero(self) -> bool {
        matches!(self, Self::Known(0))
    }

    /// Fold another amount in, staying unknown unless both are known.
    ///
    /// The absorbing rule is the whole point: `Known(400) + Unknown` is
    /// `Unknown`, because a total that is known to be at least 400 is not a
    /// total.
    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => Self::Known(a.saturating_add(b)),
            _ => Self::Unknown,
        }
    }

    /// Subtract `other` from `self`, never going below zero.
    #[must_use]
    pub const fn saturating_sub(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => Self::Known(a.saturating_sub(b)),
            _ => Self::Unknown,
        }
    }

    /// Compare two amounts. Unknown equals only unknown; a known figure never
    /// compares equal to it, `0` included.
    #[must_use]
    pub const fn same_as(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Known(a), Self::Known(b)) if a == b
        ) || (self.is_unknown() && other.is_unknown())
    }
}

/// The measured shape of a completed call, as the ledger records it.
///
/// A thin newtype over [`Usage`] so the receipt's numbers keep the crate's own
/// field names: `prompt`, `output`, `cached`, `written`, `calls`.
pub type Reported = Usage;

/// `prompt − cached`: the input the model had never seen before.
///
/// Saturating, because `cached > prompt` is a provider bug and the honest floor
/// is zero new input rather than a negative number.
#[must_use]
pub const fn fresh_input(usage: Usage) -> u64 {
    usage.prompt.saturating_sub(usage.cached)
}

/// `prompt + output`: what the call read and what it wrote.
///
/// Identical to [`Usage::total`] — the alias exists so a cost call site reads
/// the same word the plan does, and so the two can never drift apart.
#[must_use]
pub const fn total(usage: Usage) -> u64 {
    usage.total()
}

/// The full derived split of one call, for a ledger event or a table.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Split {
    /// Newly seen input: `prompt − cached`.
    pub fresh: u64,
    /// Input the provider served from cache, included again in `prompt`.
    pub cached: u64,
    /// Generated tokens.
    pub output: u64,
    /// `prompt + output`.
    pub total: u64,
    /// `fresh + output` — `Usage::billed`, the legacy allowance metric.
    pub billed: u64,
    /// Prompt tokens written into the provider's cache by this call.
    pub written: u64,
    /// Model calls this covers.
    pub calls: u64,
}

impl Split {
    /// Derive every figure from one measured usage.
    #[must_use]
    pub fn of(usage: Usage) -> Self {
        Self {
            fresh: fresh_input(usage),
            cached: usage.cached,
            output: usage.output,
            total: total(usage),
            billed: usage.billed(),
            written: usage.written,
            calls: usage.calls,
        }
    }
}

/// The capacity the ledger will admit, in tokens.
///
/// Both figures are [`TokenAmount`] so an unconfigured ceiling is an absence
/// rather than an accidental zero that refuses everything.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Ceiling on capacity reserved but not yet reconciled.
    pub reserved_capacity: TokenAmount,
    /// Ceiling on a single reservation's estimate.
    pub per_call_allowance: TokenAmount,
}

impl Default for Limits {
    /// The plan's default profile: one million tokens of standing reservation,
    /// thirty-two thousand for any single call.
    fn default() -> Self {
        Self {
            reserved_capacity: TokenAmount::Known(1_000_000),
            per_call_allowance: TokenAmount::Known(32_000),
        }
    }
}

/// Whether the ledger took capacity, and if not, why.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    /// Capacity is held; the caller may dispatch.
    Reserved,
    /// The estimate has no number, so it cannot be bounded.
    UnknownEstimate,
    /// The estimate alone is over [`Limits::per_call_allowance`].
    OverAllowance {
        /// What was asked for.
        estimated: u64,
        /// What the profile permits.
        allowance: u64,
    },
    /// Standing reservations plus this estimate would pass
    /// [`Limits::reserved_capacity`].
    OverCapacity {
        /// What would become outstanding.
        would_reserve: u64,
        /// The ceiling.
        capacity: u64,
        /// Standing reservations now.
        outstanding: u64,
    },
}

/// Why a ledger operation was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LedgerError {
    /// Nothing was reserved under this key, so there is nothing to reconcile.
    ///
    /// This is the ordering guarantee made checkable: a receipt cannot be
    /// booked unless a reservation for it came first.
    NoReservation,
    /// The reservation was already reconciled or released.
    AlreadySettled,
    /// The estimate or the actual usage had no number where one is required.
    Unmeasured,
}

impl std::fmt::Display for LedgerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::NoReservation => "no reservation was made for this operation",
            Self::AlreadySettled => "the reservation was already settled",
            Self::Unmeasured => "the amount is unknown and cannot be settled precisely",
        };
        f.write_str(text)
    }
}

impl std::error::Error for LedgerError {}

/// Lifecycle of one reservation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReservationState {
    /// Capacity is held; the call has not completed.
    Outstanding,
    /// The call completed and its usage was booked.
    Reconciled,
    /// The call never happened; every reserved token came back.
    Released,
}

/// Capacity held for one call, from reservation to settlement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reservation {
    /// The operation this capacity is for.
    pub operation_id: String,
    /// Which try at that operation — retries reserve afresh.
    pub attempt: u64,
    /// Dedupe key from the frozen contract helper.
    pub idempotency_key: String,
    /// Scope-and-policy capacity token from the frozen contract helper.
    pub capacity_token: String,
    /// Capacity reserved before dispatch.
    pub reserved: TokenAmount,
    /// What the receipt said, once there was one.
    pub actual: TokenAmount,
    /// `actual − reserved` when the call cost more than the estimate.
    pub overrun: TokenAmount,
    /// The derived split, when the receipt carried numbers.
    pub split: Option<Split>,
    /// Where this reservation is in its life.
    pub state: ReservationState,
}

impl Reservation {
    /// Whether capacity is still held for this call.
    #[must_use]
    pub const fn is_outstanding(&self) -> bool {
        matches!(self.state, ReservationState::Outstanding)
    }
}

/// The ledger's totals, as ordered record fields for the run log.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LedgerState {
    /// Standing reservations at this instant.
    pub outstanding: TokenAmount,
    /// [`Ledger::usage`], summed.
    pub prompt: u64,
    /// [`Ledger::usage`], summed.
    pub output: u64,
    /// [`Ledger::usage`], summed.
    pub cached: u64,
    /// [`Ledger::usage`], summed.
    pub written: u64,
    /// [`Ledger::usage`], summed.
    pub calls: u64,
    /// `prompt + output`, summed.
    pub total: u64,
    /// `prompt − cached`, summed.
    pub fresh: u64,
    /// Reservations made.
    pub reservations: u64,
    /// Reservations whose actual usage had no number. Never folded into the
    /// totals above as a zero.
    pub unknown_reconciliations: u64,
    /// Reservations settled with numbers.
    pub measured_reconciliations: u64,
}

/// The token ledger: bounded reservations over the run's own accounting.
#[derive(Clone, Debug)]
pub struct Ledger {
    limits: Limits,
    usage: Usage,
    reservations: BTreeMap<String, Reservation>,
    outstanding: TokenAmount,
    events: Vec<Event>,
    sequence: u64,
    run_id: String,
    unknown_reconciliations: u64,
    measured_reconciliations: u64,
}

impl Ledger {
    /// A ledger for `run_id` under `limits`.
    #[must_use]
    pub fn new(run_id: impl Into<String>, limits: Limits) -> Self {
        Self {
            limits,
            usage: Usage::default(),
            reservations: BTreeMap::new(),
            outstanding: TokenAmount::Known(0),
            events: Vec::new(),
            sequence: 0,
            run_id: run_id.into(),
            unknown_reconciliations: 0,
            measured_reconciliations: 0,
        }
    }

    /// The profile's ceilings.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Which run this ledger books against.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Capacity reserved and not yet reconciled.
    #[must_use]
    pub const fn outstanding(&self) -> TokenAmount {
        self.outstanding
    }

    /// Every reconciled call, summed — the `run_model::TokenLedger::total`
    /// equivalent, with the crate's own field names.
    #[must_use]
    pub const fn usage(&self) -> Usage {
        self.usage
    }

    /// Reservations whose receipt carried no numbers.
    #[must_use]
    pub const fn unknown_reconciliations(&self) -> u64 {
        self.unknown_reconciliations
    }

    /// The events this ledger has recorded, oldest first.
    #[must_use]
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Take the recorded events, for a caller that appends them to the run log.
    ///
    /// The ledger keeps its own list rather than writing into
    /// [`crate::run_log::RunLog`] directly so that a refused reservation, a
    /// failed run and a test can all read the same sequence without a second
    /// writer contending for the log's lock. A live caller drains this after
    /// each operation and appends through the run log's single writer.
    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// The reservation for `operation_id`'s `attempt`, if there is one.
    #[must_use]
    pub fn reservation(&self, operation_id: &str, attempt: u64) -> Option<&Reservation> {
        self.reservations
            .get(&reservation_key(operation_id, attempt))
    }

    /// Every reservation, ordered by operation then attempt.
    #[must_use]
    pub fn reservations(&self) -> impl Iterator<Item = &Reservation> {
        self.reservations.values()
    }

    /// The ordered snapshot the run log records.
    #[must_use]
    pub fn state(&self) -> LedgerState {
        LedgerState {
            outstanding: self.outstanding,
            prompt: self.usage.prompt,
            output: self.usage.output,
            cached: self.usage.cached,
            written: self.usage.written,
            calls: self.usage.calls,
            total: self.usage.total(),
            fresh: fresh_input(self.usage),
            reservations: self.reservations.len() as u64,
            unknown_reconciliations: self.unknown_reconciliations,
            measured_reconciliations: self.measured_reconciliations,
        }
    }

    /// Reserve estimated token capacity for `operation_id` BEFORE dispatch.
    ///
    /// Returns the [`Reservation`] only when capacity is held and the event
    /// recording it has been appended. Any other outcome means: do not
    /// dispatch. The estimate is a [`TokenAmount`], so an estimate nobody
    /// measured is refused ([`Admission::UnknownEstimate`]) rather than
    /// admitting a call against a zero the ledger would then have to invent.
    ///
    /// On success the caller dispatches, and MUST later call
    /// [`Ledger::reconcile`] or [`Ledger::release`] — an outstanding
    /// reservation holds capacity until one of them runs.
    pub fn reserve(
        &mut self,
        operation_id: &str,
        attempt: u64,
        estimated: TokenAmount,
    ) -> Result<(Reservation, Admission), LedgerError> {
        let estimated = match estimated.known() {
            Some(n) => n,
            None => {
                self.commit(
                    Some(operation_id.to_owned()),
                    "capacity_refused",
                    format!(
                        "{{\"operation_id\":{},\"attempt\":{},\"reason\":\"unknown_estimate\"}}",
                        json_string(operation_id),
                        attempt
                    ),
                );
                return Ok((
                    Reservation {
                        operation_id: operation_id.to_owned(),
                        attempt,
                        idempotency_key: String::new(),
                        capacity_token: String::new(),
                        reserved: TokenAmount::Unknown,
                        actual: TokenAmount::Unknown,
                        overrun: TokenAmount::Unknown,
                        split: None,
                        state: ReservationState::Released,
                    },
                    Admission::UnknownEstimate,
                ));
            }
        };

        if let Some(allowance) = self.limits.per_call_allowance.known() {
            if estimated > allowance {
                self.commit(
                    Some(operation_id.to_owned()),
                    "capacity_refused",
                    format!(
                        "{{\"operation_id\":{},\"attempt\":{},\"reason\":\"over_allowance\",\"estimated\":{},\"allowance\":{}}}",
                        json_string(operation_id),
                        attempt,
                        estimated,
                        allowance
                    ),
                );
                return Ok((
                    Reservation {
                        operation_id: operation_id.to_owned(),
                        attempt,
                        idempotency_key: String::new(),
                        capacity_token: String::new(),
                        reserved: TokenAmount::Known(estimated),
                        actual: TokenAmount::Unknown,
                        overrun: TokenAmount::Unknown,
                        split: None,
                        state: ReservationState::Released,
                    },
                    Admission::OverAllowance {
                        estimated,
                        allowance,
                    },
                ));
            }
        }

        let outstanding = self.outstanding.known().unwrap_or(0);
        let would_reserve = outstanding.saturating_add(estimated);
        if let Some(capacity) = self.limits.reserved_capacity.known() {
            if would_reserve > capacity {
                self.commit(
                    Some(operation_id.to_owned()),
                    "capacity_refused",
                    format!(
                        "{{\"operation_id\":{},\"attempt\":{},\"reason\":\"over_capacity\",\"would_reserve\":{},\"capacity\":{},\"outstanding\":{}}}",
                        json_string(operation_id),
                        attempt,
                        would_reserve,
                        capacity,
                        outstanding
                    ),
                );
                return Ok((
                    Reservation {
                        operation_id: operation_id.to_owned(),
                        attempt,
                        idempotency_key: String::new(),
                        capacity_token: String::new(),
                        reserved: TokenAmount::Known(estimated),
                        actual: TokenAmount::Unknown,
                        overrun: TokenAmount::Unknown,
                        split: None,
                        state: ReservationState::Released,
                    },
                    Admission::OverCapacity {
                        would_reserve,
                        capacity,
                        outstanding,
                    },
                ));
            }
        }

        let reservation = Reservation {
            operation_id: operation_id.to_owned(),
            attempt,
            // The frozen form per contract message #502 — the seam mints the
            // key in exactly one place, `dispatch::frozen_idempotency_key`.
            idempotency_key: crate::dispatch::frozen_idempotency_key(
                operation_id,
                u32::try_from(attempt).unwrap_or(u32::MAX),
                &self.run_id,
            ),
            capacity_token: crate::contracts::capacity_token(
                operation_id,
                &self.run_id,
                &SCHEMA_VERSION.to_string(),
            ),
            reserved: TokenAmount::Known(estimated),
            actual: TokenAmount::Unknown,
            overrun: TokenAmount::Unknown,
            split: None,
            state: ReservationState::Outstanding,
        };

        self.reservations
            .insert(reservation_key(operation_id, attempt), reservation.clone());
        self.outstanding = self.outstanding.saturating_add(TokenAmount::Known(estimated));

        // The event is committed BEFORE the caller can dispatch: it is pushed
        // here, and `reserve` returns only afterwards.
        self.commit(
            Some(operation_id.to_owned()),
            "capacity_reserved",
            format!(
                "{{\"operation_id\":{},\"attempt\":{},\"reserved\":{},\"outstanding\":{}}}",
                json_string(operation_id),
                attempt,
                estimated,
                self.outstanding.known().unwrap_or(0)
            ),
        );

        Ok((reservation, Admission::Reserved))
    }

    /// Book a completed call against its reservation.
    ///
    /// `actual` is `None` when the receipt carried no usage at all. That is
    /// preserved as [`TokenAmount::Unknown`], counted in
    /// [`Ledger::unknown_reconciliations`], and deliberately NOT added to
    /// [`Ledger::usage`] — adding a zero would claim a measurement.
    ///
    /// The reservation's whole estimate comes back to the standing pool, and
    /// the measured total takes its place in `outstanding` only for as long as
    /// this call's accounting is the newest: the returned [`ReconcileOutcome`]
    /// carries `released` so a caller can see the surplus immediately.
    pub fn reconcile(
        &mut self,
        operation_id: &str,
        attempt: u64,
        actual: Option<Usage>,
    ) -> Result<ReconcileOutcome, LedgerError> {
        let key = reservation_key(operation_id, attempt);
        let reservation = self
            .reservations
            .get(&key)
            .ok_or(LedgerError::NoReservation)?
            .clone();
        if !reservation.is_outstanding() {
            return Err(LedgerError::AlreadySettled);
        }

        let reserved = reservation.reserved.known().unwrap_or(0);
        self.outstanding = self.outstanding.saturating_sub(TokenAmount::Known(reserved));

        let measured = actual.filter(|usage| !usage.is_empty());
        match measured {
            Some(usage) => {
                self.observe(usage);
                let spent = total(usage);
                let released = reserved.saturating_sub(spent);
                self.measured_reconciliations += 1;
                reservation_settled(
                    &mut self.reservations,
                    &key,
                    TokenAmount::Known(spent),
                    TokenAmount::Known(spent),
                    TokenAmount::Known(reserved.saturating_sub(spent)),
                    Some(Split::of(usage)),
                    ReservationState::Reconciled,
                );
                self.commit(
                    Some(operation_id.to_owned()),
                    "capacity_reconciled",
                    format!(
                        "{{\"operation_id\":{},\"attempt\":{},\"reserved\":{},\"actual\":{},\"released\":{},\"fresh\":{},\"cached\":{},\"output\":{},\"total\":{}}}",
                        json_string(operation_id),
                        attempt,
                        reserved,
                        spent,
                        released,
                        fresh_input(usage),
                        usage.cached,
                        usage.output,
                        spent
                    ),
                );
                Ok(ReconcileOutcome {
                    operation_id: operation_id.to_owned(),
                    attempt,
                    reserved: TokenAmount::Known(reserved),
                    actual: TokenAmount::Known(spent),
                    released: TokenAmount::Known(released),
                    overrun: TokenAmount::Known(spent.saturating_sub(reserved)),
                    split: Some(Split::of(usage)),
                })
            }
            None => {
                // No measurement. The estimate cannot be kept as if it were
                // spend, and it must not be turned into a zero. It is released
                // in full and the absence is recorded as an absence.
                self.unknown_reconciliations += 1;
                reservation_settled(
                    &mut self.reservations,
                    &key,
                    TokenAmount::Unknown,
                    TokenAmount::Unknown,
                    TokenAmount::Known(reserved),
                    None,
                    ReservationState::Reconciled,
                );
                self.commit(
                    Some(operation_id.to_owned()),
                    "capacity_reconciled_unknown",
                    format!(
                        "{{\"operation_id\":{},\"attempt\":{},\"reserved\":{},\"actual\":\"unknown\",\"released\":{}}}",
                        json_string(operation_id),
                        attempt,
                        reserved,
                        reserved
                    ),
                );
                Ok(ReconcileOutcome {
                    operation_id: operation_id.to_owned(),
                    attempt,
                    reserved: TokenAmount::Known(reserved),
                    actual: TokenAmount::Unknown,
                    released: TokenAmount::Known(reserved),
                    overrun: TokenAmount::Known(0),
                    split: None,
                })
            }
        }
    }

    /// Give back a reservation whose call never ran.
    ///
    /// The full estimate returns to the standing pool, so a dispatch that was
    /// refused downstream, timed out before its provider answered, or was
    /// cancelled does not consume capacity it never used.
    pub fn release(
        &mut self,
        operation_id: &str,
        attempt: u64,
    ) -> Result<TokenAmount, LedgerError> {
        let key = reservation_key(operation_id, attempt);
        let reservation = self
            .reservations
            .get(&key)
            .ok_or(LedgerError::NoReservation)?
            .clone();
        if !reservation.is_outstanding() {
            return Err(LedgerError::AlreadySettled);
        }
        let reserved = reservation.reserved.known().unwrap_or(0);
        self.outstanding = self.outstanding.saturating_sub(TokenAmount::Known(reserved));
        reservation_settled(
            &mut self.reservations,
            &key,
            TokenAmount::Known(0),
            TokenAmount::Known(0),
            TokenAmount::Known(reserved),
            None,
            ReservationState::Released,
        );
        self.commit(
            Some(operation_id.to_owned()),
            "capacity_released",
            format!(
                "{{\"operation_id\":{},\"attempt\":{},\"released\":{},\"outstanding\":{}}}",
                json_string(operation_id),
                attempt,
                reserved,
                self.outstanding.known().unwrap_or(0)
            ),
        );
        Ok(TokenAmount::Known(reserved))
    }

    /// Fold one measured usage into the totals, exactly as
    /// `run_model::TokenLedger` does for its `total`.
    pub fn observe(&mut self, usage: Usage) {
        self.usage.prompt = self.usage.prompt.saturating_add(usage.prompt);
        self.usage.output = self.usage.output.saturating_add(usage.output);
        self.usage.cached = self.usage.cached.saturating_add(usage.cached);
        self.usage.written = self.usage.written.saturating_add(usage.written);
        self.usage.calls = self.usage.calls.saturating_add(usage.calls);
    }

    /// Record an [`Event`] in sequence, carrying `operation_id` as its causal
    /// parent when there is one.
    ///
    /// Every state change above routes through here, so the event order in
    /// [`Ledger::events`] *is* the order the ledger acted in — which is what
    /// makes "reserve before dispatch" checkable rather than merely intended.
    fn commit(&mut self, parent: Option<String>, kind: &str, payload: String) {
        self.sequence += 1;
        self.events.push(contract_event(
            self.sequence,
            parent,
            kind,
            payload,
            self.run_id.as_str(),
        ));
    }
}

/// What [`Ledger::reconcile`] did, so a caller can act on the difference.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconcileOutcome {
    /// The operation settled.
    pub operation_id: String,
    /// Which try at it.
    pub attempt: u64,
    /// Capacity that was reserved.
    pub reserved: TokenAmount,
    /// What the receipt measured, `Unknown` when it measured nothing.
    pub actual: TokenAmount,
    /// Capacity returned to the standing pool.
    pub released: TokenAmount,
    /// `actual − reserved` when the call cost more than the estimate.
    pub overrun: TokenAmount,
    /// The derived split, absent when the receipt had no numbers.
    pub split: Option<Split>,
}

impl ReconcileOutcome {
    /// Whether the receipt measured nothing.
    #[must_use]
    pub const fn was_unknown(&self) -> bool {
        self.actual.is_unknown()
    }
}

fn reservation_key(operation_id: &str, attempt: u64) -> String {
    format!("{operation_id}\u{1f}{attempt}")
}

fn reservation_settled(
    reservations: &mut BTreeMap<String, Reservation>,
    key: &str,
    actual: TokenAmount,
    spent: TokenAmount,
    overrun: TokenAmount,
    split: Option<Split>,
    state: ReservationState,
) {
    if let Some(slot) = reservations.get_mut(key) {
        slot.actual = actual;
        slot.overrun = overrun;
        slot.split = split;
        slot.state = state;
        let _ = spent;
    }
}

/// Build the frozen contract's [`Event`] from the fields this ledger knows.
///
/// Kept as one function on purpose. `contracts.rs` lands from a sibling worker,
/// and the parts of an `Event` this module has to spell out in Rust — the
/// payload as a canonical JSON string, the committed durability, the schema
/// version — are all here and nowhere else, so a spelling that differs from the
/// sibling's is a one-place repair rather than a scattered one.
fn contract_event(
    sequence: u64,
    parent_operation: Option<String>,
    kind: &str,
    payload: String,
    run_id: &str,
) -> Event {
    let mut fields = vec![("run_id", Json::s(run_id)), ("kind", Json::s(kind))];
    if let Some(parent) = parent_operation {
        fields.push(("parent_operation", Json::s(&parent)));
    }
    fields.push(("payload", Json::Str(payload)));
    Event {
        sequence,
        causal_parent: None,
        payload_version: SCHEMA_VERSION,
        durability: Durability::Committed,
        payload: Json::obj(fields),
    }
}

/// A minimal, deterministic JSON string literal: quotes and backslashes escaped,
/// everything else passed through. std-only, matching the crate's canonical
/// style, and used only for the small envelopes above.
fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The ledger's view of a [`Request`]'s identity and its reservation ceiling,
/// so a dispatch site never has to restate the frozen field names.
#[must_use]
pub fn requested_estimate(request: &Request, estimated: TokenAmount) -> TokenAmount {
    if estimated.is_unknown() {
        if let Some(allowance) = request.max_resource_allowance {
            return TokenAmount::Known(allowance);
        }
    }
    estimated
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(prompt: u64, output: u64, cached: u64) -> Usage {
        Usage {
            prompt,
            output,
            cached,
            written: 0,
            calls: 1,
        }
    }

    fn ledger() -> Ledger {
        Ledger::new("run-1", Limits::default())
    }

    /// Capacity is held, and the event recording it exists, before the caller
    /// is allowed to dispatch.
    #[test]
    fn reserve_happens_before_dispatch() {
        let mut ledger = ledger();
        let (reservation, admission) = ledger
            .reserve("op-1", 0, TokenAmount::Known(500))
            .expect("reserve");
        assert_eq!(admission, Admission::Reserved);
        assert_eq!(reservation.state, ReservationState::Outstanding);
        assert_eq!(reservation.reserved, TokenAmount::Known(500));
        // The event exists BEFORE dispatch, and the caller holds the capacity.
        assert_eq!(ledger.events().len(), 1);
        assert_eq!(
            ledger.events()[0].payload.get("kind").and_then(Json::as_str),
            Some("capacity_reserved"),
            "the reservation is recorded as an Event before dispatch: {:?}",
            ledger.events()[0].payload
        );
        assert_eq!(ledger.outstanding(), TokenAmount::Known(500));

        // Dispatch would happen here. Nothing can be booked for an operation
        // that was never reserved, so the ordering is enforced, not assumed.
        assert_eq!(
            ledger.reconcile("op-never", 0, Some(usage(10, 10, 0))),
            Err(LedgerError::NoReservation)
        );
        assert_eq!(
            ledger.release("op-never", 0),
            Err(LedgerError::NoReservation)
        );

        // Only now does the call complete.
        let outcome = ledger
            .reconcile("op-1", 0, Some(usage(300, 100, 0)))
            .expect("reconcile");
        assert_eq!(outcome.released, TokenAmount::Known(100));
        let kinds: Vec<&str> = ledger
            .events()
            .iter()
            .map(|event| {
                if event.payload.get("kind").and_then(Json::as_str)
                    == Some("capacity_reconciled")
                {
                    "reconciled"
                } else {
                    "reserved"
                }
            })
            .collect();
        assert_eq!(kinds, vec!["reserved", "reconciled"]);
    }

    /// A receipt replaces the estimate: the surplus comes back, the measured
    /// total is booked, and an overrun is visible rather than swallowed.
    #[test]
    fn reconcile_adjusts_reserved_against_actual() {
        let mut ledger = ledger();
        ledger
            .reserve("op-1", 0, TokenAmount::Known(1_000))
            .expect("reserve");
        assert_eq!(ledger.outstanding(), TokenAmount::Known(1_000));

        let outcome = ledger
            .reconcile("op-1", 0, Some(usage(600, 150, 100)))
            .expect("reconcile");
        assert_eq!(outcome.reserved, TokenAmount::Known(1_000));
        assert_eq!(outcome.actual, TokenAmount::Known(750));
        assert_eq!(outcome.released, TokenAmount::Known(250));
        assert_eq!(outcome.overrun, TokenAmount::Known(0));
        assert_eq!(ledger.outstanding(), TokenAmount::Known(0));
        // The booked figure is the receipt's, not the estimate's.
        assert_eq!(ledger.usage().total(), 750);

        // A call that costs more than it reserved reports the overrun.
        ledger
            .reserve("op-2", 0, TokenAmount::Known(100))
            .expect("reserve");
        let over = ledger
            .reconcile("op-2", 0, Some(usage(200, 50, 0)))
            .expect("reconcile");
        assert_eq!(over.released, TokenAmount::Known(0));
        assert_eq!(over.overrun, TokenAmount::Known(150));
        assert_eq!(over.actual, TokenAmount::Known(250));

        // A settled reservation is not settled twice.
        assert_eq!(
            ledger.reconcile("op-2", 0, Some(usage(200, 50, 0))),
            Err(LedgerError::AlreadySettled)
        );
    }

    /// A provider that reports nothing has not reported zero.
    #[test]
    fn unknown_usage_stays_unknown() {
        let mut ledger = ledger();
        ledger
            .reserve("op-1", 0, TokenAmount::Known(400))
            .expect("reserve");
        let outcome = ledger.reconcile("op-1", 0, None).expect("reconcile");

        assert!(outcome.was_unknown());
        assert_eq!(outcome.actual, TokenAmount::Unknown);
        assert_eq!(outcome.actual, TokenAmount::Unknown);
        assert_ne!(outcome.actual, TokenAmount::Known(0));
        assert!(!outcome.actual.is_measured_zero());
        assert_eq!(outcome.actual.known(), None);
        assert_eq!(outcome.split, None);

        // Nothing was invented: the totals still show no measurement, and the
        // absence is counted as an absence.
        assert_eq!(ledger.usage().total(), 0);
        assert_eq!(ledger.usage().calls, 0);
        assert_eq!(ledger.unknown_reconciliations(), 1);
        assert_eq!(ledger.state().measured_reconciliations, 0);

        // An empty usage is the same absence, not a measured zero.
        ledger
            .reserve("op-2", 0, TokenAmount::Known(400))
            .expect("reserve");
        let empty = ledger
            .reconcile("op-2", 0, Some(Usage::default()))
            .expect("reconcile");
        assert_eq!(empty.actual, TokenAmount::Unknown);
        assert_eq!(ledger.unknown_reconciliations(), 2);
        assert_eq!(ledger.usage().total(), 0);

        // Unknown propagates as unknown through arithmetic.
        assert_eq!(
            TokenAmount::Known(400).saturating_add(TokenAmount::Unknown),
            TokenAmount::Unknown
        );
        assert!(!TokenAmount::Unknown.same_as(TokenAmount::Known(0)));
        assert!(TokenAmount::Unknown.same_as(TokenAmount::Unknown));
    }

    /// Fresh input is input minus cached input.
    #[test]
    fn fresh_input_is_prompt_minus_cached() {
        assert_eq!(fresh_input(usage(1_000, 0, 400)), 600);
        assert_eq!(fresh_input(usage(1_000, 0, 0)), 1_000);
        assert_eq!(fresh_input(usage(1_000, 50, 1_000)), 0);
        // A provider reporting more cached than prompt cannot go negative.
        assert_eq!(fresh_input(usage(100, 0, 250)), 0);

        let split = Split::of(usage(1_000, 200, 400));
        assert_eq!(split.fresh, 600);
        assert_eq!(split.cached, 400);
        assert_eq!(split.total, 1_200);
        // `billed` is fresh plus output — the legacy allowance metric.
        assert_eq!(split.billed, 800);
        assert_eq!(split.billed, split.fresh + split.output);
    }

    /// Total is input plus output, cached input included.
    #[test]
    fn total_is_prompt_plus_output() {
        assert_eq!(total(usage(1_000, 250, 0)), 1_250);
        assert_eq!(total(usage(1_000, 250, 900)), 1_250);
        assert_eq!(total(Usage::default()), 0);
        assert_eq!(total(usage(7, 3, 7)), 10);
        // The same figure the crate's own Usage reports.
        assert_eq!(total(usage(1_000, 250, 900)), usage(1_000, 250, 900).total());

        let mut ledger = ledger();
        ledger.observe(usage(100, 20, 10));
        ledger.observe(usage(50, 5, 0));
        assert_eq!(ledger.usage().prompt, 150);
        assert_eq!(ledger.usage().output, 25);
        assert_eq!(ledger.usage().cached, 10);
        assert_eq!(ledger.state().total, 175);
        assert_eq!(ledger.state().fresh, 140);
    }

    /// Capacity reserved for a call that cost less is released, not lost.
    #[test]
    fn over_reservation_is_released() {
        let mut ledger = ledger();
        ledger
            .reserve("op-1", 0, TokenAmount::Known(5_000))
            .expect("reserve");
        assert_eq!(ledger.outstanding(), TokenAmount::Known(5_000));

        let outcome = ledger
            .reconcile("op-1", 0, Some(usage(200, 100, 50)))
            .expect("reconcile");
        assert_eq!(outcome.released, TokenAmount::Known(4_700));
        assert_eq!(ledger.outstanding(), TokenAmount::Known(0));
        assert!(
            ledger.events().iter().any(|e| {
                e.payload.get("kind").and_then(Json::as_str) == Some("capacity_reconciled")
            }),
            "the release is recorded"
        );

        // A call refused downstream gives back its whole reservation.
        let (_, admission) = ledger
            .reserve("op-2", 0, TokenAmount::Known(900))
            .expect("reserve");
        assert_eq!(admission, Admission::Reserved);
        assert_eq!(ledger.release("op-2", 0), Ok(TokenAmount::Known(900)));
        assert_eq!(ledger.outstanding(), TokenAmount::Known(0));
        assert_eq!(
            ledger.reservation("op-2", 0).expect("reservation").state,
            ReservationState::Released
        );

        // The capacity that came back is spendable again.
        let (_, admission) = ledger
            .reserve("op-3", 0, TokenAmount::Known(4_600))
            .expect("reserve");
        assert_eq!(admission, Admission::Reserved);
        ledger.release("op-3", 0).expect("release");
        assert_eq!(ledger.outstanding(), TokenAmount::Known(0));
    }

    /// The profile's ceilings are enforced, not advisory.
    #[test]
    fn limits_bound_each_call_and_the_standing_pool() {
        let mut ledger = Ledger::new(
            "run-1",
            Limits {
                reserved_capacity: TokenAmount::Known(1_000),
                per_call_allowance: TokenAmount::Known(700),
            },
        );

        let (reservation, admission) = ledger
            .reserve("op-big", 0, TokenAmount::Known(800))
            .expect("reserve");
        assert_eq!(
            admission,
            Admission::OverAllowance {
                estimated: 800,
                allowance: 700
            }
        );
        assert_eq!(reservation.state, ReservationState::Released);
        assert_eq!(ledger.outstanding(), TokenAmount::Known(0));

        ledger
            .reserve("op-1", 0, TokenAmount::Known(600))
            .expect("reserve");
        let (_, admission) = ledger
            .reserve("op-2", 0, TokenAmount::Known(600))
            .expect("reserve");
        assert_eq!(
            admission,
            Admission::OverCapacity {
                would_reserve: 1_200,
                capacity: 1_000,
                outstanding: 600
            }
        );
        assert_eq!(ledger.outstanding(), TokenAmount::Known(600));

        // An estimate nobody measured is refused rather than admitted as zero.
        let (_, admission) = ledger.reserve("op-3", 0, TokenAmount::Unknown).expect("reserve");
        assert_eq!(admission, Admission::UnknownEstimate);
        assert_eq!(ledger.outstanding(), TokenAmount::Known(600));
    }
}
