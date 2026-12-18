//! The bounded scheduling policy: bound ACTIVE cells by host, provider and
//! workflow, and keep the three timing spans apart (plan §08, line 208).
//!
//! A trace that reported one undifferentiated "elapsed" number made two
//! opposite failures read the same: a cell that sat waiting because the host
//! had no capacity, and a cell that would not stop working. So the plan names
//! three spans, and this module is their policy:
//!
//! - **queued_ms** — earned while the cell waits for a slot the scheduler has
//!   not granted yet. Not the cell's fault, and not the model's.
//! - **held_ms** — earned while the cell waits on a decision or an
//!   authorization. The slot may be free; the work is not permitted yet.
//! - **working_ms** — earned while the cell is actually running.
//!
//! [`CellTiming`] holds the three, [`TimingTrace`] attributes elapsed time to
//! the right one, and [`Scheduler`] never admits a cell past a bound.
//!
//! # Three independent limit dimensions, each with a default
//!
//! Capacity is bounded on three axes at once — how many active cells one
//! **host**, one **provider** and one **workflow** may run. Each axis is a
//! [`Limit`]: a default that applies to every key, plus per-key overrides. A
//! cell is admitted only when ALL THREE admit it, so the effective concurrency
//! is the most constrained axis, and one noisy workflow cannot consume the
//! whole provider's capacity.
//!
//! # Cell timing is not wall-clock
//!
//! Every entry point takes `now_ms` from the caller. Nothing here reads a
//! clock, so a trace is reproducible and the tests assert exact spans instead
//! of racing a real timer.
//!
//! # Contract seam (and why there is no serialiser here)
//!
//! `kaos-core` is std-only: its `Cargo.toml` declares no `serde`/`serde_json`,
//! and the JSON wire layer for the multiverse contract is the frozen one the
//! run-log worker owns (`crate::multiverse_run_log::{Json, canonical_json}` in
//! this checkout; `crate::contracts::{canonical_json, sha256_hex, digest_of}`
//! once the contracts module lands). This module therefore fixes NO
//! serialisation and redefines NO frozen helper. It exposes its records as
//! ordered `(key, value)` field pairs — [`SchedulerState::record_fields`],
//! [`CellTiming::record_fields`], [`Scheduler::record_fields`] — which the
//! run log's own canonical-JSON writer turns into the JSON line. The field
//! names `queued_ms`, `held_ms` and `working_ms` are the plan's own vocabulary
//! and match `crate::multiverse_run_log::TraceRecord` exactly, so a trace from
//! here is a drop-in for that record's three optionals.

use std::collections::BTreeMap;

/// Which axis a bound is measured on.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Dimension {
    Host,
    Provider,
    Workflow,
}

impl Dimension {
    /// The dimension's name, as it appears in a record.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Provider => "provider",
            Self::Workflow => "workflow",
        }
    }
}

/// The default number of ACTIVE cells allowed per host.
pub const DEFAULT_HOST_LIMIT: u64 = 4;
/// The default number of ACTIVE cells allowed per provider.
pub const DEFAULT_PROVIDER_LIMIT: u64 = 8;
/// The default number of ACTIVE cells allowed per workflow.
pub const DEFAULT_WORKFLOW_LIMIT: u64 = 4;

/// A limit along one dimension: a default for every key, plus per-key
/// overrides.
///
/// `default == u64::MAX` means unbounded, which is the honest way to say "this
/// axis does not constrain" rather than a magic zero.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Limit {
    default: u64,
    per_key: BTreeMap<String, u64>,
}

impl Limit {
    /// A limit whose default applies to every key, with no overrides.
    pub fn new(default: u64) -> Self {
        Self {
            default,
            per_key: BTreeMap::new(),
        }
    }

    /// This axis constrains nothing.
    pub fn unbounded() -> Self {
        Self::new(u64::MAX)
    }

    /// A limit with one key-specific override. Chainable.
    pub fn with(mut self, key: &str, limit: u64) -> Self {
        self.per_key.insert(key.to_string(), limit);
        self
    }

    /// The configured default, for every key without an override.
    pub fn default_limit(&self) -> u64 {
        self.default
    }

    /// Every key-specific override.
    pub fn overrides(&self) -> &BTreeMap<String, u64> {
        &self.per_key
    }

    /// The bound that applies to `key`.
    pub fn for_key(&self, key: &str) -> u64 {
        self.per_key.get(key).copied().unwrap_or(self.default)
    }

    /// True when `key` has its own limit rather than inheriting the default.
    pub fn is_configured(&self, key: &str) -> bool {
        self.per_key.contains_key(key)
    }
}

/// The three independent limit dimensions, each configurable, each with a
/// default.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bounds {
    pub host: Limit,
    pub provider: Limit,
    pub workflow: Limit,
}

impl Default for Bounds {
    /// The defaults this crate ships: at most [`DEFAULT_HOST_LIMIT`] active
    /// cells on one host, [`DEFAULT_PROVIDER_LIMIT`] on one provider and
    /// [`DEFAULT_WORKFLOW_LIMIT`] on one workflow. A smaller workflow default
    /// than the provider default is deliberate — the point of the workflow
    /// axis is to keep one workflow from spending the provider's whole
    /// allowance.
    fn default() -> Self {
        Self {
            host: Limit::new(DEFAULT_HOST_LIMIT),
            provider: Limit::new(DEFAULT_PROVIDER_LIMIT),
            workflow: Limit::new(DEFAULT_WORKFLOW_LIMIT),
        }
    }
}

impl Bounds {
    /// The axis named by `dimension`.
    pub fn get(&self, dimension: Dimension) -> &Limit {
        match dimension {
            Dimension::Host => &self.host,
            Dimension::Provider => &self.provider,
            Dimension::Workflow => &self.workflow,
        }
    }

    /// The bound that applies to `key` on `dimension`.
    pub fn limit_for(&self, dimension: Dimension, key: &str) -> u64 {
        self.get(dimension).for_key(key)
    }

    /// The bounds as ordered record fields, one triple per axis.
    pub fn record_fields(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for dimension in [Dimension::Host, Dimension::Provider, Dimension::Workflow] {
            let limit = self.get(dimension);
            out.push((
                format!("{}_default", dimension.as_str()),
                limit.default_limit().to_string(),
            ));
            for (key, value) in limit.overrides() {
                out.push((format!("{}.{}", dimension.as_str(), key), value.to_string()));
            }
        }
        out
    }
}

/// How long one cell spent in each span, in milliseconds.
///
/// The three spans are recorded separately because they answer different
/// questions. [`CellTiming::total`] exists for a human reader; the module
/// never merges the three into one field, because merging is the bug the plan
/// is guarding against.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CellTiming {
    /// Time waiting for a slot the scheduler had not granted.
    pub queued_ms: u64,
    /// Time waiting on a decision or an authorization.
    pub held_ms: u64,
    /// Time actually running.
    pub working_ms: u64,
}

impl CellTiming {
    pub fn new() -> Self {
        Self::default()
    }

    /// Accrue waiting-for-a-slot time. Saturating, so a bad `now_ms` cannot
    /// wrap into a smaller span.
    pub fn add_queued(&mut self, ms: u64) {
        self.queued_ms = self.queued_ms.saturating_add(ms);
    }

    /// Accrue waiting-on-authorization time.
    pub fn add_held(&mut self, ms: u64) {
        self.held_ms = self.held_ms.saturating_add(ms);
    }

    /// Accrue running time.
    pub fn add_working(&mut self, ms: u64) {
        self.working_ms = self.working_ms.saturating_add(ms);
    }

    /// Accrue `ms` into `phase`, the single accumulation entry point.
    pub fn add(&mut self, phase: Phase, ms: u64) {
        match phase {
            Phase::Queued => self.add_queued(ms),
            Phase::Held => self.add_held(ms),
            Phase::Working => self.add_working(ms),
        }
    }

    /// The span accrued for `phase`.
    pub fn get(&self, phase: Phase) -> u64 {
        match phase {
            Phase::Queued => self.queued_ms,
            Phase::Held => self.held_ms,
            Phase::Working => self.working_ms,
        }
    }

    /// The three spans summed — for a reader, never for a record.
    pub fn total(&self) -> u64 {
        self.queued_ms
            .saturating_add(self.held_ms)
            .saturating_add(self.working_ms)
    }

    /// The three spans as ordered record fields, named exactly as the plan
    /// names them and as `multiverse_run_log::TraceRecord` spells them.
    pub fn record_fields(&self) -> Vec<(&'static str, String)> {
        vec![
            ("queued_ms", self.queued_ms.to_string()),
            ("held_ms", self.held_ms.to_string()),
            ("working_ms", self.working_ms.to_string()),
        ]
    }
}

/// The three spans a cell passes through.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Phase {
    Queued,
    Held,
    Working,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Held => "held",
            Self::Working => "working",
        }
    }
}

/// Attributes elapsed time to the phase it belongs to.
///
/// Time is injected: [`TimingTrace::enter`] takes the moment it is called, so
/// the difference between two entries is the span, and no timer is read here.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TimingTrace {
    cell: CellTiming,
    open: Option<(Phase, u64)>,
}

impl TimingTrace {
    pub fn new() -> Self {
        Self::default()
    }

    /// Enter `phase` at `now_ms`, closing whatever phase was open and
    /// accruing its span.
    pub fn enter(&mut self, phase: Phase, now_ms: u64) {
        self.close(now_ms);
        self.open = Some((phase, now_ms));
    }

    /// Close the open phase at `now_ms`. Idempotent on an already-closed
    /// trace.
    pub fn finish(&mut self, now_ms: u64) {
        self.close(now_ms);
        self.open = None;
    }

    /// The phase currently open, if any.
    pub fn current_phase(&self) -> Option<Phase> {
        self.open.map(|(phase, _)| phase)
    }

    /// The accumulated spans.
    pub fn cell(&self) -> &CellTiming {
        &self.cell
    }

    /// Take the accumulated spans, closing the open phase at `now_ms` first.
    pub fn into_cell(mut self, now_ms: u64) -> CellTiming {
        self.finish(now_ms);
        self.cell
    }

    /// Accrue the open phase up to `now_ms` and hand back the accumulator,
    /// leaving the trace usable.
    pub fn snapshot(&mut self, now_ms: u64) -> CellTiming {
        self.close(now_ms);
        if let Some((phase, _)) = self.open {
            self.open = Some((phase, now_ms));
        }
        self.cell
    }

    fn close(&mut self, now_ms: u64) {
        if let Some((phase, started)) = self.open {
            // A caller that passes an earlier `now_ms` than the phase start
            // accrues nothing rather than wrapping.
            self.cell.add(phase, now_ms.saturating_sub(started));
        }
    }
}

/// The identity of a cell: which operation, and on which three axes it is
/// bounded.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct CellKey {
    pub operation_id: String,
    /// The host the cell runs on.
    pub host: String,
    /// The provider the host serves the cell from.
    pub provider: String,
    /// The workflow the cell belongs to.
    pub workflow: String,
}

impl CellKey {
    pub fn new(
        operation_id: impl Into<String>,
        host: impl Into<String>,
        provider: impl Into<String>,
        workflow: impl Into<String>,
    ) -> Self {
        Self {
            operation_id: operation_id.into(),
            host: host.into(),
            provider: provider.into(),
            workflow: workflow.into(),
        }
    }

    /// The key that bounds this cell on `dimension`.
    pub fn key_for(&self, dimension: Dimension) -> &str {
        match dimension {
            Dimension::Host => &self.host,
            Dimension::Provider => &self.provider,
            Dimension::Workflow => &self.workflow,
        }
    }
}

/// Why a cell is held: it is not waiting for a slot, it is waiting for
/// permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HoldReason {
    /// A policy decision has not arrived.
    AwaitingDecision,
    /// A decision allowed it but the authorization has not.
    AwaitingAuthorization,
}

impl HoldReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AwaitingDecision => "awaiting_decision",
            Self::AwaitingAuthorization => "awaiting_authorization",
        }
    }
}

/// Which bounds a cell is over.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BlockedBy {
    pub host: bool,
    pub provider: bool,
    pub workflow: bool,
}

impl BlockedBy {
    /// The dimensions this block names, in axis order.
    pub fn dimensions(&self) -> Vec<Dimension> {
        let mut out = Vec::new();
        if self.host {
            out.push(Dimension::Host);
        }
        if self.provider {
            out.push(Dimension::Provider);
        }
        if self.workflow {
            out.push(Dimension::Workflow);
        }
        out
    }

    /// True when the cell is over no bound.
    pub fn is_free(&self) -> bool {
        !(self.host || self.provider || self.workflow)
    }

    /// The block as one comma-separated string, or `none`.
    pub fn as_str(&self) -> String {
        let names: Vec<&str> = self.dimensions().iter().map(|d| d.as_str()).collect();
        if names.is_empty() {
            "none".to_string()
        } else {
            names.join(",")
        }
    }
}

/// What the scheduler did with a submitted cell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Admission {
    /// It is running now; it occupies a slot on all three axes.
    Running,
    /// Over a bound: queued, not running, and holding no slot.
    Queued {
        /// Zero-based place in the queue.
        position: usize,
        blocked_by: BlockedBy,
    },
    /// Waiting for permission, holding no slot.
    Held { reason: HoldReason },
}

impl Admission {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// The phase a newly admitted, queued or held cell is in.
    pub fn phase(&self) -> Phase {
        match self {
            Self::Running => Phase::Working,
            Self::Queued { .. } => Phase::Queued,
            Self::Held { .. } => Phase::Held,
        }
    }
}

/// A cell the scheduler holds.
#[derive(Clone, Debug, Eq, PartialEq)]
struct LiveCell {
    key: CellKey,
    trace: TimingTrace,
    /// Set only for a held cell, so the state records *why* it is held
    /// instead of guessing one reason for all of them.
    hold_reason: Option<HoldReason>,
}

/// One cell's timing, as a run-log record carries it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimingRecord {
    pub operation_id: String,
    /// The phase the cell is in now.
    pub phase: Option<Phase>,
    /// How long it has been in that phase so far.
    pub current_ms: u64,
    pub timing: CellTiming,
}

impl TimingRecord {
    /// The record as ordered fields: identity, current phase, then the three
    /// spans under the plan's own names.
    pub fn record_fields(&self) -> Vec<(String, String)> {
        let mut out = vec![
            ("operation_id".to_string(), self.operation_id.clone()),
            (
                "phase".to_string(),
                self.phase.map(|p| p.as_str().to_string()).unwrap_or_default(),
            ),
            ("current_ms".to_string(), self.current_ms.to_string()),
        ];
        for (key, value) in self.timing.record_fields() {
            out.push((key.to_string(), value));
        }
        out
    }
}

/// The scheduler's state, so the run log can record it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SchedulerState {
    pub bounds: Bounds,
    /// Active cells, in admission order.
    pub running: Vec<TimingRecord>,
    /// Queued operation ids, in queue order.
    pub queued: Vec<String>,
    /// Held operation ids with the reason they are held.
    pub held: Vec<(String, HoldReason)>,
}

impl SchedulerState {
    /// The bounds plus the live occupancy, as ordered record fields.
    ///
    /// Occupancy itself is queried on the [`Scheduler`] that still holds the
    /// cells' keys ([`Scheduler::active_count`]); this type is the record, so
    /// it stays a plain snapshot the run log can write out.
    pub fn record_fields(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![
            ("running".to_string(), self.running.len().to_string()),
            ("queued".to_string(), self.queued.len().to_string()),
            ("held".to_string(), self.held.len().to_string()),
        ];
        for (key, value) in self.bounds.record_fields() {
            out.push((key, value));
        }
        for record in &self.running {
            out.push((
                format!("running.{}", record.operation_id),
                record
                    .record_fields()
                    .into_iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(" "),
            ));
        }
        for (operation_id, reason) in &self.held {
            out.push((
                format!("held.{}", operation_id),
                reason.as_str().to_string(),
            ));
        }
        out
    }
}

/// The bounded scheduler.
///
/// It owns who is running, who is queued and who is held, and every admission
/// decision goes through one test: all three axes must have room. Nothing
/// else admits a cell, so the bounds cannot be exceeded by a caller that
/// forgets to check them.
#[derive(Clone, Debug)]
pub struct Scheduler {
    bounds: Bounds,
    running: Vec<LiveCell>,
    queued: Vec<LiveCell>,
    held: Vec<LiveCell>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new(Bounds::default())
    }
}

impl Scheduler {
    pub fn new(bounds: Bounds) -> Self {
        Self {
            bounds,
            running: Vec::new(),
            queued: Vec::new(),
            held: Vec::new(),
        }
    }

    pub fn bounds(&self) -> &Bounds {
        &self.bounds
    }

    /// Replace the bounds. Cells already running stay running; the new bounds
    /// govern the next admission, so lowering a bound never evicts work that
    /// was legitimately admitted.
    pub fn set_bounds(&mut self, bounds: Bounds) {
        self.bounds = bounds;
    }

    /// Which bounds `key` is over right now.
    pub fn blocked_by(&self, key: &CellKey) -> BlockedBy {
        BlockedBy {
            host: self.at_bound(Dimension::Host, key),
            provider: self.at_bound(Dimension::Provider, key),
            workflow: self.at_bound(Dimension::Workflow, key),
        }
    }

    /// True when this axis has no room for another cell carrying `key`'s value.
    fn at_bound(&self, dimension: Dimension, key: &CellKey) -> bool {
        let limit = self.bounds.limit_for(dimension, key.key_for(dimension));
        if limit == u64::MAX {
            return false;
        }
        self.active_count(dimension, key.key_for(dimension)) >= limit
    }

    /// How many active cells carry `value` on `dimension`.
    pub fn active_count(&self, dimension: Dimension, value: &str) -> u64 {
        self.running
            .iter()
            .filter(|cell| cell.key.key_for(dimension) == value)
            .count() as u64
    }

    /// Submit a cell.
    ///
    /// An unauthorized cell is HELD — it accrues held time and occupies no
    /// slot. An authorized cell that is over any bound is QUEUED, not running,
    /// and accrues queued time. Only a cell that clears all three bounds runs.
    pub fn submit(&mut self, key: CellKey, authorized: bool, now_ms: u64) -> Admission {
        if !authorized {
            self.hold(key, HoldReason::AwaitingAuthorization, now_ms);
            return Admission::Held {
                reason: HoldReason::AwaitingAuthorization,
            };
        }
        self.admit_or_queue(key, now_ms)
    }

    /// Hold a cell awaiting a policy decision, accruing held time.
    pub fn submit_awaiting_decision(&mut self, key: CellKey, now_ms: u64) -> Admission {
        self.hold(key, HoldReason::AwaitingDecision, now_ms);
        Admission::Held {
            reason: HoldReason::AwaitingDecision,
        }
    }

    fn hold(&mut self, key: CellKey, reason: HoldReason, now_ms: u64) {
        let mut trace = TimingTrace::new();
        trace.enter(Phase::Held, now_ms);
        self.held.push(LiveCell {
            key,
            trace,
            hold_reason: Some(reason),
        });
    }

    fn admit_or_queue(&mut self, key: CellKey, now_ms: u64) -> Admission {
        if self.blocked_by(&key).is_free() {
            self.start(key, now_ms);
            return Admission::Running;
        }
        let blocked_by = self.blocked_by(&key);
        let mut trace = TimingTrace::new();
        trace.enter(Phase::Queued, now_ms);
        let position = self.queued.len();
        self.queued.push(LiveCell {
            key,
            trace,
            hold_reason: None,
        });
        Admission::Queued {
            position,
            blocked_by,
        }
    }

    fn start(&mut self, key: CellKey, now_ms: u64) {
        let mut trace = TimingTrace::new();
        trace.enter(Phase::Working, now_ms);
        self.running.push(LiveCell {
            key,
            trace,
            hold_reason: None,
        });
    }

    /// The authorization arrived. A held cell is re-evaluated: it starts if
    /// all three bounds admit it, and is queued otherwise. Its held span is
    /// closed at `now_ms` either way.
    pub fn authorize(&mut self, operation_id: &str, now_ms: u64) -> Option<Admission> {
        let index = self
            .held
            .iter()
            .position(|cell| cell.key.operation_id == operation_id)?;
        let mut cell = self.held.remove(index);
        let key = cell.key.clone();
        // The cell keeps its own trace across the move: entering the next
        // phase closes the held span at `now_ms`, so the held milliseconds it
        // earned are never discarded and never mixed into the queued span.
        if self.blocked_by(&key).is_free() {
            cell.trace.enter(Phase::Working, now_ms);
            cell.hold_reason = None;
            self.running.push(cell);
            Some(Admission::Running)
        } else {
            let blocked_by = self.blocked_by(&key);
            cell.trace.enter(Phase::Queued, now_ms);
            cell.hold_reason = None;
            let position = self.queued.len();
            self.queued.push(cell);
            Some(Admission::Queued {
                position,
                blocked_by,
            })
        }
    }

    /// The cell finished. Its working span is closed at `now_ms`, its slot is
    /// freed, and the queue is pumped in order: every queued cell that now
    /// fits starts, and the rest keep their place.
    /// A caller that wants a finished cell's own spans reads them with
    /// [`Scheduler::timing`] *before* releasing it: once the cell is gone from
    /// the scheduler there is nothing left to attribute time to, and a
    /// post-hoc span would be a guess.
    pub fn release(&mut self, operation_id: &str, now_ms: u64) -> Vec<String> {
        match self
            .running
            .iter()
            .position(|cell| cell.key.operation_id == operation_id)
        {
            Some(index) => {
                let mut departed = self.running.remove(index);
                // Close its working span at the release moment so the record
                // it carried is complete before it leaves.
                departed.trace.finish(now_ms);
            }
            None => return Vec::new(),
        }
        self.pump(now_ms)
    }

    /// Admit queued cells, in order, while the bounds allow.
    pub fn pump(&mut self, now_ms: u64) -> Vec<String> {
        let mut promoted = Vec::new();
        let mut index = 0;
        while index < self.queued.len() {
            if self.blocked_by(&self.queued[index].key).is_free() {
                let mut cell = self.queued.remove(index);
                cell.trace.enter(Phase::Working, now_ms);
                promoted.push(cell.key.operation_id.clone());
                self.running.push(cell);
            } else {
                index += 1;
            }
        }
        promoted
    }

    /// The cell's timing so far, with its open phase accrued to `now_ms`.
    pub fn timing(&mut self, operation_id: &str, now_ms: u64) -> Option<TimingRecord> {
        for held_of in [&mut self.running, &mut self.queued, &mut self.held] {
            if let Some(cell) = held_of
                .iter_mut()
                .find(|cell| cell.key.operation_id == operation_id)
            {
                let phase = cell.trace.current_phase();
                let timing = cell.trace.snapshot(now_ms);
                let current_ms = phase.map(|p| timing.get(p)).unwrap_or(0);
                return Some(TimingRecord {
                    operation_id: cell.key.operation_id.clone(),
                    phase,
                    current_ms,
                    timing,
                });
            }
        }
        None
    }

    /// The scheduler's state, so the run log can record it. Spans are accrued
    /// to `now_ms`.
    pub fn state(&mut self, now_ms: u64) -> SchedulerState {
        let mut running = Vec::new();
        for cell in &mut self.running {
            let phase = cell.trace.current_phase();
            let timing = cell.trace.snapshot(now_ms);
            running.push(TimingRecord {
                operation_id: cell.key.operation_id.clone(),
                phase,
                current_ms: phase.map(|p| timing.get(p)).unwrap_or(0),
                timing,
            });
        }
        SchedulerState {
            bounds: self.bounds.clone(),
            running,
            queued: self.queued.iter().map(|c| c.key.operation_id.clone()).collect(),
            held: self
                .held
                .iter()
                .map(|cell| {
                    (
                        cell.key.operation_id.clone(),
                        cell.hold_reason.unwrap_or(HoldReason::AwaitingAuthorization),
                    )
                })
                .collect(),
        }
    }

    /// The state as ordered record fields, with the bounds folded in.
    pub fn record_fields(&mut self, now_ms: u64) -> Vec<(String, String)> {
        self.state(now_ms).record_fields()
    }

    /// Active operation ids, in admission order.
    pub fn running_ids(&self) -> Vec<String> {
        self.running
            .iter()
            .map(|c| c.key.operation_id.clone())
            .collect()
    }

    /// Queued operation ids, in queue order.
    pub fn queued_ids(&self) -> Vec<String> {
        self.queued
            .iter()
            .map(|c| c.key.operation_id.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str, host: &str, provider: &str, workflow: &str) -> CellKey {
        CellKey::new(id, host, provider, workflow)
    }

    // ----- host bound enforced -------------------------------------------------

    #[test]
    fn host_bound_is_enforced() {
        let bounds = Bounds {
            host: Limit::new(2),
            provider: Limit::unbounded(),
            workflow: Limit::unbounded(),
        };
        let mut scheduler = Scheduler::new(bounds);

        assert!(scheduler
            .submit(key("a", "h1", "p1", "w1"), true, 0)
            .is_running());
        assert!(scheduler
            .submit(key("b", "h1", "p1", "w2"), true, 0)
            .is_running());

        // The host's third cell is over the bound. A different host is not.
        match scheduler.submit(key("c", "h1", "p1", "w3"), true, 0) {
            Admission::Queued { blocked_by, .. } => {
                assert_eq!(blocked_by.dimensions(), vec![Dimension::Host]);
            }
            other => panic!("expected queued, got {other:?}"),
        }
        assert_eq!(scheduler.active_count(Dimension::Host, "h1"), 2);
        assert!(scheduler
            .submit(key("d", "h2", "p1", "w1"), true, 0)
            .is_running());
        assert_eq!(scheduler.active_count(Dimension::Host, "h2"), 1);
        assert_eq!(scheduler.running_ids().len(), 3);
    }

    // ----- provider bound enforced --------------------------------------------

    #[test]
    fn provider_bound_is_enforced() {
        let bounds = Bounds {
            host: Limit::unbounded(),
            provider: Limit::new(1).with("p1", 2),
            workflow: Limit::unbounded(),
        };
        let mut scheduler = Scheduler::new(bounds.clone());

        // p1 gets its configured 2, not the default 1.
        assert!(scheduler
            .submit(key("a", "h1", "p1", "w1"), true, 0)
            .is_running());
        assert!(scheduler
            .submit(key("b", "h2", "p1", "w2"), true, 0)
            .is_running());
        match scheduler.submit(key("c", "h3", "p1", "w3"), true, 0) {
            Admission::Queued { blocked_by, .. } => {
                assert_eq!(blocked_by.dimensions(), vec![Dimension::Provider]);
            }
            other => panic!("expected queued, got {other:?}"),
        }

        // Another provider keeps the default of 1.
        assert!(scheduler
            .submit(key("d", "h1", "p2", "w1"), true, 0)
            .is_running());
        match scheduler.submit(key("e", "h2", "p2", "w2"), true, 0) {
            Admission::Queued { blocked_by, .. } => {
                assert_eq!(blocked_by.dimensions(), vec![Dimension::Provider]);
            }
            other => panic!("expected queued, got {other:?}"),
        }
        assert_eq!(scheduler.active_count(Dimension::Provider, "p1"), 2);
        assert_eq!(scheduler.active_count(Dimension::Provider, "p2"), 1);
        assert!(bounds.provider.is_configured("p1"));
    }

    // ----- workflow bound enforced --------------------------------------------

    #[test]
    fn workflow_bound_is_enforced() {
        let bounds = Bounds {
            host: Limit::unbounded(),
            provider: Limit::unbounded(),
            workflow: Limit::new(1),
        };
        let mut scheduler = Scheduler::new(bounds);

        assert!(scheduler
            .submit(key("a", "h1", "p1", "wf"), true, 0)
            .is_running());
        match scheduler.submit(key("b", "h2", "p2", "wf"), true, 0) {
            Admission::Queued { blocked_by, .. } => {
                assert_eq!(blocked_by.dimensions(), vec![Dimension::Workflow]);
            }
            other => panic!("expected queued, got {other:?}"),
        }
        // The same provider and host are free; only the workflow is full.
        assert!(scheduler
            .submit(key("c", "h2", "p2", "other"), true, 0)
            .is_running());
        assert_eq!(scheduler.active_count(Dimension::Workflow, "wf"), 1);
    }

    // ----- over a bound means queued, not running -----------------------------

    #[test]
    fn a_cell_over_a_bound_is_queued_not_running() {
        let bounds = Bounds {
            host: Limit::new(1),
            provider: Limit::new(1),
            workflow: Limit::new(1),
        };
        let mut scheduler = Scheduler::new(bounds);
        assert!(scheduler
            .submit(key("first", "h1", "p1", "w1"), true, 0)
            .is_running());

        let admission = scheduler.submit(key("second", "h1", "p1", "w1"), true, 0);
        match &admission {
            Admission::Queued {
                position,
                blocked_by,
            } => {
                assert_eq!(*position, 0);
                // All three axes are full at once.
                assert_eq!(
                    blocked_by.dimensions(),
                    vec![Dimension::Host, Dimension::Provider, Dimension::Workflow]
                );
            }
            other => panic!("expected queued, got {other:?}"),
        }
        // Queued is not running, and the bounds were never exceeded.
        assert_eq!(scheduler.running_ids(), vec!["first".to_string()]);
        assert_eq!(scheduler.queued_ids(), vec!["second".to_string()]);
        assert_eq!(scheduler.active_count(Dimension::Host, "h1"), 1);

        // The queued cell runs only when a slot frees, and it runs then.
        let promoted = scheduler.release("first", 5);
        assert_eq!(promoted, vec!["second".to_string()]);
        assert_eq!(scheduler.running_ids(), vec!["second".to_string()]);
        assert_eq!(scheduler.queued_ids(), Vec::<String>::new());
    }

    #[test]
    fn the_scheduler_never_exceeds_the_bound_under_pressure() {
        let bounds = Bounds {
            host: Limit::new(2),
            provider: Limit::new(3),
            workflow: Limit::new(2),
        };
        let mut scheduler = Scheduler::new(bounds.clone());
        for index in 0..12u64 {
            let workflow = format!("w{}", index % 3);
            scheduler.submit(key(&format!("op{index}"), "h1", "p1", &workflow), true, 0);
        }
        for dimension in [Dimension::Host, Dimension::Provider, Dimension::Workflow] {
            let count = scheduler.active_count(dimension, "h1");
            assert!(
                count <= bounds.limit_for(dimension, "h1"),
                "{dimension:?}/h1 exceeded: {count}"
            );
        }
        assert_eq!(scheduler.active_count(Dimension::Host, "h1"), 2);
        assert_eq!(scheduler.active_count(Dimension::Provider, "p1"), 2);
        assert_eq!(scheduler.active_count(Dimension::Workflow, "w0"), 1);
        assert_eq!(scheduler.active_count(Dimension::Workflow, "w1"), 1);
        assert_eq!(scheduler.queued_ids().len(), 10);
    }

    // ----- phase attribution ---------------------------------------------------

    #[test]
    fn spans_are_attributed_to_the_right_phase() {
        // A cell that waits for a slot, then for its authorization, then runs.
        let mut trace = TimingTrace::new();
        trace.enter(Phase::Queued, 0);
        trace.enter(Phase::Held, 100);
        trace.enter(Phase::Working, 250);
        let cell = trace.into_cell(400);

        assert_eq!(cell.queued_ms, 100, "queued ran from 0 to 100");
        assert_eq!(cell.held_ms, 150, "held ran from 100 to 250");
        assert_eq!(cell.working_ms, 150, "working ran from 250 to 400");
        assert_eq!(cell.total(), 400);

        // Each span lands only in its own bucket.
        assert_eq!(cell.get(Phase::Queued), 100);
        assert_eq!(cell.get(Phase::Held), 150);
        assert_eq!(cell.get(Phase::Working), 150);
    }

    #[test]
    fn accumulation_helpers_add_to_the_named_span() {
        let mut cell = CellTiming::new();
        cell.add_queued(10);
        cell.add_queued(5);
        cell.add_held(7);
        cell.add_working(3);
        cell.add(Phase::Working, 2);

        assert_eq!(cell.queued_ms, 15);
        assert_eq!(cell.held_ms, 7);
        assert_eq!(cell.working_ms, 5);
        assert_eq!(cell.total(), 27);

        // The record keeps the plan's field names and all three spans.
        let fields = cell.record_fields();
        assert_eq!(
            fields,
            vec![
                ("queued_ms", "15".to_string()),
                ("held_ms", "7".to_string()),
                ("working_ms", "5".to_string()),
            ]
        );
    }

    #[test]
    fn the_scheduler_bounds_timing_by_the_phase_the_cell_is_in() {
        let bounds = Bounds {
            host: Limit::new(1),
            provider: Limit::new(1),
            workflow: Limit::new(1),
        };
        let mut scheduler = Scheduler::new(bounds);

        // Held: waiting on authorization, so held time and no slot.
        let admission = scheduler.submit(key("held", "h1", "p1", "w1"), false, 0);
        assert_eq!(
            admission,
            Admission::Held {
                reason: HoldReason::AwaitingAuthorization
            }
        );
        assert_eq!(scheduler.active_count(Dimension::Host, "h1"), 0);

        // Running: working time.
        assert!(scheduler
            .submit(key("run", "h1", "p1", "w1"), true, 0)
            .is_running());

        // Queued: over the bound, so queued time.
        assert_eq!(
            scheduler
                .submit(key("queued", "h1", "p1", "w1"), true, 0)
                .phase(),
            Phase::Queued
        );

        let held = scheduler.timing("held", 50).expect("held cell");
        assert_eq!(held.phase, Some(Phase::Held));
        assert_eq!(held.timing.held_ms, 50);
        assert_eq!(held.timing.queued_ms, 0);
        assert_eq!(held.timing.working_ms, 0);

        let queued = scheduler.timing("queued", 50).expect("queued cell");
        assert_eq!(queued.phase, Some(Phase::Queued));
        assert_eq!(queued.timing.queued_ms, 50);
        assert_eq!(queued.timing.held_ms, 0);
        assert_eq!(queued.timing.working_ms, 0);

        let running = scheduler.timing("run", 50).expect("running cell");
        assert_eq!(running.phase, Some(Phase::Working));
        assert_eq!(running.timing.working_ms, 50);
        assert_eq!(running.timing.queued_ms, 0);
        assert_eq!(running.timing.held_ms, 0);

        // Authorization moves held -> queued, and the spans follow: the held
        // span stops and a queued span begins, never mixed.
        let moved = scheduler.authorize("held", 70).expect("authorized");
        assert_eq!(moved.phase(), Phase::Queued);
        let record = scheduler.timing("held", 120).expect("moved cell");
        assert_eq!(record.timing.held_ms, 70);
        assert_eq!(record.timing.queued_ms, 50);
        assert_eq!(record.timing.working_ms, 0);
    }

    // ----- state is exposed for the run log -----------------------------------

    #[test]
    fn scheduler_state_is_exposed_for_the_run_log() {
        let mut scheduler = Scheduler::new(Bounds::default());
        scheduler.submit(key("a", "h1", "p1", "w1"), true, 0);
        scheduler.submit(key("b", "h1", "p1", "w1"), false, 0);

        let state = scheduler.state(10);
        assert_eq!(state.running.len(), 1);
        assert_eq!(state.held.len(), 1);
        assert_eq!(state.bounds, Bounds::default());

        let fields = state.record_fields();
        let keys: Vec<&str> = fields.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"running"));
        assert!(keys.contains(&"queued"));
        assert!(keys.contains(&"held"));
        assert!(keys.contains(&"host_default"));

        // The trace fields are the plan's own three names.
        let record = state.running.first().expect("one running cell");
        let trace_keys: Vec<String> = record
            .record_fields()
            .iter()
            .map(|(k, _)| k.clone())
            .collect();
        for expected in ["queued_ms", "held_ms", "working_ms"] {
            assert!(
                trace_keys.iter().any(|k| k == expected),
                "timing trace must name {expected}, got {trace_keys:?}"
            );
        }
    }
}
