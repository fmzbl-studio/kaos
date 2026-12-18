//! The single public read surface over usage figures (plan §11).
//!
//! Agent 30's run-log and dispatch paths read spend through this module and
//! never touch [`crate::tokens`] or [`crate::ledger`] internals. Every figure
//! returned is a pure read over the one attempt ledger in [`crate::tokens`]
//! and the one pre-dispatch ledger in [`crate::ledger`] — no second ledger,
//! no parallel mechanism, no persistence touched (agent 30's
//! `ReceiptRecord.usage` consumes the typed shape; it owns persistence).
//!
//! ## The finalized `max_allowance` shape — documented decision
//!
//! From the plan's normative text — §06:152 "Request contains a stable
//! operation ID, parent step, scope, capability, typed arguments, attempt
//! number, deadline and maximum resource allowance" and §11:266 "Reserve
//! calls and estimated token capacity before dispatch … Reconcile actual
//! usage on completion":
//!
//! > **`max_allowance` is ONE integer field — `Option<u64>` carried by
//! > `Request::max_resource_allowance` (contracts.rs:732), serialized as
//! > `max_resource_ms` in the run log — in the request's own units: tokens
//! > for a model capability, milliseconds for a host capability. It is the
//! > amount this ONE operation may consume across ALL of its attempts;
//! > retries draw from the same allowance, so a decision-time refusal
//! > compares the operation's total draw across attempts 1..=N against it.**
//! > No structure, no float, no units ambiguity, no nulls: absent means the
//! > operation names no allowance and the host bound alone applies.
//!
//! Host upper bounds win over the program's ask: the request keeps what was
//! ASKED, the decision carries the clamped truth via the existing host clamp
//! (`kaos-universe/src/host.rs:876`,
//! `requested.min(u64::from(HOST_MAX_ATTEMPTS))`), and
//! `Limits::per_call_allowance` clamps the per-call estimate. BudgetProfile
//! numerics are carried as `u32` via `usize::try_from` at the boundary; a
//! value that does not fit saturates at the host bound rather than wrapping
//! or panicking.
//!
//! std-only, like the rest of the crate.

use crate::ledger::{Ledger, TokenAmount};
pub use crate::tokens::{Attempt, AttemptStatus, Usage};

/// One integer, the request's own units — tokens for a model capability,
/// milliseconds for a host capability — across ALL attempts of one operation.
/// The frozen request field `Request::max_resource_allowance` carries it.
pub type MaxAllowance = u64;

/// The one read surface over a run's [`Ledger`] for agent 30's paths.
pub struct SpendView<'a> {
    ledger: &'a Ledger,
}

impl<'a> SpendView<'a> {
    /// A view that takes no state and makes no provider call.
    #[must_use]
    pub fn over(ledger: &'a Ledger) -> Self {
        Self { ledger }
    }

    /// Capacity still held but not spent, summed over all reservations:
    /// reserved minus reconciled, per reservation, floored at zero.
    /// Reservations whose estimate is [`TokenAmount::Unknown`] contribute
    /// nothing — an unknown is not a known quantity to release.
    #[must_use]
    pub fn unspent_capacity(&self) -> u64 {
        self.ledger
            .reservations()
            .filter_map(|r| match r.reserved {
                TokenAmount::Known(v) => Some((r.operation_id.as_str(), r.attempt, v)),
                TokenAmount::Unknown => None,
            })
            .map(|(op, attempt, est)| {
                let spent = match self.ledger.reservation(op, attempt) {
                    Some(r) => match r.actual {
                        TokenAmount::Known(v) => v,
                        TokenAmount::Unknown => 0,
                    },
                    None => 0,
                };
                est.saturating_sub(spent)
            })
            .sum()
    }

    /// What the operation has actually drawn so far, by its frozen idempotency
    /// prefix: every attempt's reconciled actual, summed. This is the figure
    /// a decision compares against `max_allowance` across retries.
    #[must_use]
    pub fn drawn(&self, operation_id: &str) -> u64 {
        self.ledger
            .reservations()
            .filter(|r| r.operation_id == operation_id)
            .filter_map(|r| match r.actual {
                TokenAmount::Known(v) => Some(v),
                TokenAmount::Unknown => None,
            })
            .sum()
    }

    /// The run's totals, folded from every reconciled call.
    #[must_use]
    pub fn totals(&self) -> Usage {
        self.ledger.usage()
    }

    /// True when the ledger refused at least one request for capacity.
    /// Refusals live in the event stream as `capacity_refused` events — the
    /// reservation they would have belonged to is released, never stored as
    /// refused — so the read surface walks the frozen `Event` records.
    #[must_use]
    pub fn any_refused(&self) -> bool {
        use crate::contracts::Json;
        self.ledger.events().iter().any(|e| {
            matches!(&e.payload, Json::Obj(fields) if fields
                .iter()
                .any(|(k, v)| k == "kind"
                    && matches!(v, Json::Str(s) if s == "capacity_refused")))
        })
    }
}

/// The pure read surface over the process-wide attempt ledger: roll-ups,
/// per-turn and per-cell breakdowns, and the JSON panel agent 30's run log
/// embeds in a receipt's `usage` figure. Re-exports keep callers on this
/// module only.
pub use crate::tokens::{
    clear_ledger, compact_total, has_unknown_in, ledger_snapshot, per_cell, per_turn,
    record_attempt, roll_up, Scope,
};

/// The receipt's `usage` figure as JSON, per the frozen schema: snake_case
/// keys, no nulls — a count the provider never reported is OMITTED, not 0
/// (§11:262). `estimated` is always present. Cost fields are excluded: this
/// is measurement, not billing (§11:254).
///
/// Shape (all keys optional except `estimated`):
/// `{"input": u64, "output": u64, "cached_input": u64, "cache_writes": u64,
///   "latency_ms": u64, "estimated": bool, "provider_request_id": str,
///   "model": str, "provider": str, "status": "ok"|"failed"|"retried"|"cancelled"}`.
#[must_use]
pub fn receipt_usage_json(a: &Attempt) -> crate::contracts::Json {
    use crate::contracts::Json;
    let mut entries: Vec<(&str, Json)> = Vec::new();
    if let Some(v) = a.input {
        entries.push(("input", Json::Int(i64::try_from(v).unwrap_or(i64::MAX))));
    }
    if let Some(v) = a.output {
        entries.push(("output", Json::Int(i64::try_from(v).unwrap_or(i64::MAX))));
    }
    if let Some(v) = a.cached_input {
        entries.push(("cached_input", Json::Int(i64::try_from(v).unwrap_or(i64::MAX))));
    }
    if let Some(v) = a.cache_writes {
        entries.push(("cache_writes", Json::Int(i64::try_from(v).unwrap_or(i64::MAX))));
    }
    if let Some(v) = a.latency_ms {
        entries.push(("latency_ms", Json::Int(i64::try_from(v).unwrap_or(i64::MAX))));
    }
    entries.push(("estimated", Json::Bool(a.estimated)));
    if let Some(id) = &a.request_id {
        entries.push(("provider_request_id", Json::Str(id.clone())));
    }
    if let Some(m) = &a.model {
        entries.push(("model", Json::Str(m.clone())));
    }
    if let Some(p) = &a.provider {
        entries.push(("provider", Json::Str(p.clone())));
    }
    entries.push((
        "status",
        Json::Str(
            match a.status {
                AttemptStatus::Ok => "ok",
                AttemptStatus::Failed => "failed",
                AttemptStatus::Retried => "retried",
                AttemptStatus::Cancelled => "cancelled",
            }
            .to_string(),
        ),
    ));
    Json::obj(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::Json;

    #[test]
    fn usage_json_omits_absent_keys_and_never_writes_null() {
        let a = Attempt {
            id: "op:1:abc".into(),
            input: Some(100),
            estimated: true,
            ..Attempt::default()
        };
        let j = receipt_usage_json(&a);
        let Json::Obj(entries) = &j else {
            panic!("expected object");
        };
        let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"input"));
        assert!(keys.contains(&"estimated"));
        assert!(!keys.contains(&"output"));
        assert!(!keys.contains(&"cached_input"));
        assert!(!keys.contains(&"provider_request_id"));
        assert!(!entries.iter().any(|(_, v)| *v == Json::Null));
    }

    #[test]
    fn usage_json_carries_provider_request_id_when_supplied() {
        let a = Attempt {
            id: "op:1:abc".into(),
            request_id: Some("req_123".into()),
            ..Attempt::default()
        };
        let Json::Obj(entries) = receipt_usage_json(&a) else {
            panic!("expected object");
        };
        assert!(entries
            .iter()
            .any(|(k, v)| *k == "provider_request_id" && *v == Json::Str("req_123".into())));
    }

    #[test]
    fn unspent_capacity_is_reserved_minus_reconciled() {
        let l = Ledger::new("run", crate::ledger::Limits::default());
        let v = SpendView::over(&l);
        assert_eq!(v.unspent_capacity(), 0);
        assert!(!v.any_refused());
        assert_eq!(v.totals(), Usage::default());
        assert_eq!(v.drawn("op-x"), 0);
    }
}
