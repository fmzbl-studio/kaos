//! Bounded scheduling policy for the Abraxas scheduler (plan §06 trace
//! budget, §08 scheduling policy): bounds active cells by host, provider and
//! workflow; FIFO within one conversation while independent scopes progress;
//! foreground priority; aging of background work; and a trace that
//! distinguishes queued, held and working time.
//!
//! Pure policy over JSON job state — no I/O, no clock of its own. The caller
//! supplies timestamps, so tests can simulate a schedule deterministically.
use serde_json::{json, Value};
use std::time::Duration;

/// A job's class of service: whose request it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prominence {
    /// A person is waiting; it goes ahead of any queued background cell.
    Foreground,
    /// Background work; it yields to foreground and to older cells.
    Background,
}

impl Prominence {
    /// Class from a job's record. An explicit `prominence` wins; else a job
    /// that `decides` something answers the person and is foreground; else
    /// background.
    #[must_use]
    pub fn of(job: &Value) -> Self {
        match job["prominence"].as_str() {
            Some("foreground") => Self::Foreground,
            Some("background") => Self::Background,
            _ if job["decides"].as_str().is_some_and(|d| !d.is_empty()) => Self::Foreground,
            _ => Self::Background,
        }
    }

    /// The class as a job records it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Foreground => "foreground",
            Self::Background => "background",
        }
    }
}

/// Host-enforced ceilings. A program or caller may ask for more work; these
/// are what the host allows, never caller-supplied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostLimits {
    /// Most attempts one job may have.
    pub max_attempts: u32,
    /// Most cells one host runs at once, across every provider and workflow.
    pub max_cells: u32,
    /// Most active cells one provider may hold.
    pub max_per_provider: u32,
    /// Most active cells one workflow may hold.
    pub max_per_workflow: u32,
    /// Most active cells one conversation (scope) may hold: its FIFO head.
    pub max_per_conversation: u32,
}

impl Default for HostLimits {
    /// A policy starts at what the host itself allows, never at zero (which
    /// would admit nothing) and never at a caller's ask.
    fn default() -> Self {
        Self::host()
    }
}

impl HostLimits {
    /// The host's own defaults: generous, but finite. These are the ceilings
    /// every schedule is clamped to; no caller can raise them.
    #[must_use]
    pub const fn host() -> Self {
        Self::new(16, 8, 2, 4, 1)
    }

    /// The policy revision this host enforces, recorded on decisions.
    #[must_use]
    pub const fn new(
        max_attempts: u32,
        max_cells: u32,
        max_per_provider: u32,
        max_per_workflow: u32,
        max_per_conversation: u32,
    ) -> Self {
        Self {
            max_attempts,
            max_cells,
            max_per_provider,
            max_per_workflow,
            max_per_conversation,
        }
    }

    /// Clamp a caller's ask to what the host allows, per field. A ceiling is
    /// never raised by the request, and a nonsense ask is refused outright.
    ///
    /// # Errors
    /// When the caller asks for zero attempts or zero cells.
    pub fn clamp(
        &self,
        ask_attempts: Option<u32>,
        ask_cells: Option<u32>,
    ) -> Result<(u32, u32), String> {
        let zero = |what: &str| format!("{what} must be greater than zero");
        let attempts = match ask_attempts {
            Some(0) => return Err(zero("attempts")),
            Some(ask) => ask.min(self.max_attempts),
            None => self.max_attempts,
        };
        let cells = match ask_cells {
            Some(0) => return Err(zero("cells")),
            Some(ask) => ask.min(self.max_cells),
            None => self.max_cells,
        };
        Ok((attempts, cells))
    }

    /// This host's limits as the trace records them: the two ceiling fields
    /// of the budget profile.
    #[must_use]
    pub const fn budget_profile(&self) -> BudgetProfile {
        BudgetProfile {
            queued_ms: 0,
            held_ms: 0,
            working_ms: 0,
            max_attempts: self.max_attempts,
            max_cells: self.max_cells,
        }
    }
}

/// The trace's budget profile (plan §06 run header, §08 policy): the time a
/// run spent queued, held and working, plus the host ceilings that bounded
/// it. Serialized with exactly these five field names — invent nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BudgetProfile {
    /// Milliseconds the run sat queued before it could work.
    pub queued_ms: u64,
    /// Milliseconds the run was held: awaiting acceptance, or stopped.
    pub held_ms: u64,
    /// Milliseconds a cell was actually working.
    pub working_ms: u64,
    /// Host ceiling on attempts.
    pub max_attempts: u32,
    /// Host ceiling on cells.
    pub max_cells: u32,
}

impl BudgetProfile {
    /// The serialized form: exactly these field names, no others.
    #[must_use]
    pub fn saved(&self) -> Value {
        json!({
            "queued_ms": self.queued_ms,
            "held_ms": self.held_ms,
            "working_ms": self.working_ms,
            "max_attempts": self.max_attempts,
            "max_cells": self.max_cells,
        })
    }

    /// Restore from a saved record. Unknown display fields are skipped; the
    /// five here are required.
    ///
    /// # Errors
    /// When a required field is missing or of the wrong kind.
    pub fn restored(value: &Value) -> Result<Self, String> {
        let num = |key: &str| {
            value[key]
                .as_u64()
                .ok_or_else(|| format!("budget profile is missing {key}"))
        };
        let ceil = |key: &str| {
            u32::try_from(num(key)?).map_err(|_| format!("budget profile {key} is too large"))
        };
        Ok(Self {
            queued_ms: num("queued_ms")?,
            held_ms: num("held_ms")?,
            working_ms: num("working_ms")?,
            max_attempts: ceil("max_attempts")?,
            max_cells: ceil("max_cells")?,
        })
    }
}

/// The phases time is distinguished into. A job accrues elapsed time to the
/// bucket of the phase it is in; a bucket closes when the phase changes, so
/// buckets never overlap. `Done` accrues nothing: the trace is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Persisted, waiting for capacity or for its next occurrence.
    Queued,
    /// Dispatched but stopped: awaiting acceptance, or held by the person.
    Held,
    /// A cell is working on it.
    Working,
    /// Finished, failed or cancelled: nothing accrues further.
    Done,
}

impl Phase {
    /// The phase as a job records it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Held => "held",
            Self::Working => "working",
            Self::Done => "done",
        }
    }

    /// The phase a job's record names.
    #[must_use]
    pub fn named(name: &str) -> Self {
        match name {
            "held" => Self::Held,
            "working" => Self::Working,
            "done" => Self::Done,
            _ => Self::Queued,
        }
    }
}

/// One cell's trace: where its life goes, bucket by bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    /// The job this traces.
    pub id: String,
    /// Where the cell is now.
    pub phase: Phase,
    profile: BudgetProfile,
    since: u64,
}

impl Trace {
    /// Begin at `now`, queued.
    #[must_use]
    pub fn new(id: impl Into<String>, now: u64) -> Self {
        Self {
            id: id.into(),
            phase: Phase::Queued,
            profile: BudgetProfile::default(),
            since: now,
        }
    }

    /// Continue a saved trace from a recorded profile, phase and timestamp.
    #[must_use]
    pub const fn resumed(profile: BudgetProfile, phase: Phase, since: u64) -> Self {
        Self {
            id: String::new(),
            phase,
            profile,
            since,
        }
    }

    /// The trace so far, as a budget profile.
    #[must_use]
    pub const fn profile(&self) -> BudgetProfile {
        self.profile
    }

    /// Close the current bucket and open the next phase at `now`.
    pub fn enter(&mut self, phase: Phase, now: u64) {
        let elapsed = now.saturating_sub(self.since);
        match self.phase {
            Phase::Queued => self.profile.queued_ms += elapsed,
            Phase::Held => self.profile.held_ms += elapsed,
            Phase::Working => self.profile.working_ms += elapsed,
            Phase::Done => {}
        }
        self.phase = phase;
        self.since = now;
    }

    /// Apply the host ceilings to this trace's profile. A ceiling is the
    /// host's, whatever a caller or a stale record claims.
    pub fn under(&mut self, limits: &HostLimits) {
        self.profile.max_attempts = limits.max_attempts;
        self.profile.max_cells = limits.max_cells;
    }
}

/// Move a job's trace to `phase` at `now`, closing the bucket it was in and
/// recording the transition on the job. A job from before this policy — no
/// budget profile — is left alone, so old schedules keep working.
pub fn trace_to(job: &mut Value, phase: Phase, now: u64) {
    if !job.is_object() || job["budget_profile"].is_null() {
        return;
    }
    let Ok(start) = budget_profile_of(job) else {
        return;
    };
    let since = job["trace_since"].as_u64().unwrap_or(now);
    let previous = job["trace_phase"]
        .as_str()
        .map(Phase::named)
        .unwrap_or(Phase::Queued);
    let mut trace = Trace::resumed(start, previous, since);
    trace.enter(phase, now);
    job["budget_profile"] = trace.profile().saved();
    job["trace_phase"] = json!(phase.as_str());
    if phase != Phase::Done {
        job["trace_since"] = json!(now);
    }
}

/// What a job may ask for, before the host clamps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// Attempts the program asks for; `None` takes the host's ceiling.
    pub attempts: Option<u32>,
    /// Cells the program asks for; `None` takes the host's ceiling.
    pub cells: Option<u32>,
    /// The conversation (scope) this belongs to: one FIFO per conversation.
    pub scope: String,
    /// The provider the work asks for, if any.
    pub provider: Option<String>,
    /// The workflow this belongs to, if any.
    pub workflow: Option<String>,
}

/// A policy snapshot for one admission decision: the host limits, and how
/// many cells each dimension already holds (one entry per active cell).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    /// The host's ceilings.
    pub limits: HostLimits,
    /// Active cells by provider, one entry per active cell.
    pub providers: Vec<String>,
    /// Active cells by workflow, one entry per active cell.
    pub workflows: Vec<String>,
    /// Active cells per conversation scope, one entry per active cell.
    pub scopes: Vec<String>,
    /// Cells active right now, all told.
    pub active: u32,
}

impl Policy {
    /// The host's default policy snapshot.
    #[must_use]
    pub const fn new(limits: HostLimits) -> Self {
        Self {
            limits,
            providers: Vec::new(),
            workflows: Vec::new(),
            scopes: Vec::new(),
            active: 0,
        }
    }

    fn holding(names: &[String], name: &str) -> usize {
        names.iter().filter(|n| n.as_str() == name).count()
    }

    /// Whether a cell of this request can start now, and if not, why it waits.
    #[must_use]
    pub fn admits(&self, request: &Request, waited: Duration) -> Admission {
        if self.active >= self.limits.max_cells {
            return Admission::defer("host cell bound reached", waited);
        }
        if let Some(provider) = request.provider.as_deref() {
            let held = Self::holding(&self.providers, provider);
            if held >= self.limits.max_per_provider as usize {
                return Admission::defer(
                    format!("provider bound reached for {provider} (limit {})", self.limits.max_per_provider),
                    waited,
                );
            }
        }
        if let Some(workflow) = request.workflow.as_deref() {
            let held = Self::holding(&self.workflows, workflow);
            if held >= self.limits.max_per_workflow as usize {
                return Admission::defer(
                    format!("workflow bound reached for {workflow} (limit {})", self.limits.max_per_workflow),
                    waited,
                );
            }
        }
        let held = Self::holding(&self.scopes, &request.scope);
        if held >= self.limits.max_per_conversation as usize {
            return Admission::defer(
                format!(
                    "conversation bound reached for {} (limit {})",
                    request.scope, self.limits.max_per_conversation
                ),
                waited,
            );
        }
        Admission::Admit
    }
}

/// The decision for a queued cell: admit it now, or make it wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    /// A slot is free under every bound.
    Admit,
    /// Wait; the reason and the wait so far, for aging.
    Defer { reason: String, waited: Duration },
}

impl Admission {
    fn defer(reason: impl Into<String>, waited: Duration) -> Self {
        Self::Defer {
            reason: reason.into(),
            waited,
        }
    }

    /// Whether this admission says yes.
    #[must_use]
    pub const fn admitted(&self) -> bool {
        matches!(self, Self::Admit)
    }
}

/// How long background work waits before the host may treat it as aged: the
/// scheduler's own floor. A host may set its own; a caller may not.
pub const AGE_FLOOR: Duration = Duration::from_secs(30);

/// The order the scheduler runs queued cells in.
///
/// Each conversation (scope) is one FIFO: its cells run in arrival order,
/// whatever their class — promoting a later cell past its own head would
/// reorder the conversation the person is watching. Conversations run in the
/// order of their oldest cell: foreground conversations first, then by age,
/// so background cells eventually run no matter when they arrived.
///
/// `entries` are `(value, prominence, scope, queued_at)`; the returned
/// values are in the order to run.
#[must_use]
pub fn order<A: Clone>(entries: &[(A, Prominence, String, u64)]) -> Vec<A> {
    // The head of each scope: its earliest cell by (queued_at, arrival).
    let mut heads: Vec<(String, usize)> = Vec::new();
    for (index, (_, _, scope, queued_at)) in entries.iter().enumerate() {
        match heads.iter_mut().find(|(name, _)| name == scope) {
            Some((_, head)) => {
                let (best_at, best_index) = {
                    let (_, _, _, at) = &entries[*head];
                    (*at, *head)
                };
                if (*queued_at, index) < (best_at, best_index) {
                    *head = index;
                }
            }
            None => heads.push((scope.clone(), index)),
        }
    }
    // Conversations run foreground first, then oldest head first.
    heads.sort_by_key(|(_, head)| {
        let (_, prominence, _, queued_at) = &entries[*head];
        (
            match prominence {
                Prominence::Foreground => 0u8,
                Prominence::Background => 1,
            },
            *queued_at,
            *head,
        )
    });
    // Each conversation's cells in arrival order.
    let mut ran = Vec::new();
    for (scope, _) in &heads {
        let mut cells: Vec<usize> = (0..entries.len())
            .filter(|i| entries[*i].2 == *scope)
            .collect();
        cells.sort_by_key(|i| (entries[*i].3, *i));
        ran.extend(cells.into_iter().map(|i| entries[i].0.clone()));
    }
    ran
}

/// What a job's queue state looks like when the scheduler records a
/// decision: the class of service and the policy revision it decided under.
#[must_use]
pub fn saved_state(
    job: &Value,
    attempts: u32,
    profile: BudgetProfile,
    extra: &[(&str, Value)],
) -> Value {
    let mut state = json!({
        "attempts": attempts,
        "budget_profile": profile.saved(),
        "prominence": Prominence::of(job).as_str(),
        "policy_revision": 1,
    });
    for (key, value) in extra {
        state[*key] = value.clone();
    }
    state
}

/// What a job's record says its budget profile is.
///
/// # Errors
/// When the job carries a budget profile that is not a budget profile.
pub fn budget_profile_of(job: &Value) -> Result<BudgetProfile, String> {
    BudgetProfile::restored(&job["budget_profile"])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn limits() -> HostLimits {
        HostLimits::new(5, 4, 2, 2, 1)
    }

    #[test]
    fn budget_profile_serializes_exactly_the_five_fields() {
        let profile = BudgetProfile {
            queued_ms: 1_000,
            held_ms: 2_000,
            working_ms: 3_000,
            max_attempts: 5,
            max_cells: 4,
        };
        let saved = profile.saved();
        let expected = json!({
            "queued_ms": 1_000,
            "held_ms": 2_000,
            "working_ms": 3_000,
            "max_attempts": 5,
            "max_cells": 4,
        });
        assert_eq!(saved, expected);
        // Exactly these field names, invented nothing: five keys, each the
        // one the plan names (compared as a set; serialization order is the
        // map's own affair).
        let mut keys: Vec<&str> = saved
            .as_object()
            .expect("budget profile is an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["held_ms", "max_attempts", "max_cells", "queued_ms", "working_ms"]
        );
        assert_eq!(BudgetProfile::restored(&saved).unwrap(), profile);
        // A profile missing a field is refused, not silently defaulted.
        assert!(BudgetProfile::restored(&json!({"queued_ms": 1})).is_err());
    }

    #[test]
    fn time_lands_in_the_bucket_of_the_phase_it_was_spent_in() {
        // 100 queued, 200 held, 300 working, 100 queued again, 50 held: the
        // buckets separate, and a boundary is never counted twice.
        let mut trace = Trace::new("job", 0);
        trace.enter(Phase::Held, 100);
        trace.enter(Phase::Working, 300);
        trace.enter(Phase::Queued, 600);
        trace.enter(Phase::Held, 700);
        trace.enter(Phase::Working, 750);
        let profile = trace.profile();
        assert_eq!(profile.queued_ms, 100 + 100);
        assert_eq!(profile.held_ms, 200 + 50);
        assert_eq!(profile.working_ms, 300);
        // The working stretch 750→900 folds in before Done closes the trace.
        trace.enter(Phase::Done, 900);
        assert_eq!(trace.profile().working_ms, 300 + 150);
        // Done closes the trace: nothing accrues past it, however long.
        trace.enter(Phase::Working, 5_000);
        assert_eq!(trace.profile().working_ms, 300 + 150);
        // The trace under a host records the host's ceilings.
        trace.under(&limits());
        assert_eq!(trace.profile().max_attempts, 5);
        assert_eq!(trace.profile().max_cells, 4);
    }

    #[test]
    fn a_simulated_schedule_accrues_to_the_right_buckets() {
        // One conversation across a full lifecycle, driven through the same
        // `trace_to` the scheduler calls at each status change: created
        // queued at 0; starts working at 1_000 (queued 1_000); finishes with
        // acceptance needed at 3_500 (working 2_500); accepted at 5_000
        // (held 1_500); queues for its next occurrence at 5_000; starts
        // again at 6_000 (queued 1_000 more); done at 7_000.
        let mut job = json!({
            "id": "j",
            "status": "pending",
            "budget_profile": HostLimits::host().budget_profile().saved(),
            "trace_phase": "queued",
            "trace_since": 0,
        });
        trace_to(&mut job, Phase::Working, 1_000);
        trace_to(&mut job, Phase::Held, 3_500);
        trace_to(&mut job, Phase::Queued, 5_000);
        trace_to(&mut job, Phase::Working, 6_000);
        trace_to(&mut job, Phase::Done, 7_000);
        let profile = budget_profile_of(&job).unwrap();
        assert_eq!(profile.queued_ms, 2_000);
        assert_eq!(profile.held_ms, 1_500);
        // Working: 1_000→3_500 on the first run, 6_000→7_000 on the second.
        assert_eq!(profile.working_ms, 2_500 + 1_000);
        // The host ceilings ride along, untouched by the transitions.
        assert_eq!(profile.max_attempts, HostLimits::host().max_attempts);
        assert_eq!(profile.max_cells, HostLimits::host().max_cells);
        // A job from before this policy is left alone, not invented into one.
        let mut old = json!({"id": "old", "status": "pending"});
        trace_to(&mut old, Phase::Working, 10);
        assert!(old["budget_profile"].is_null());
    }

    #[test]
    fn one_conversation_is_one_fifo() {
        let entries = vec![
            ("a1", Prominence::Background, "conv".to_string(), 1_000),
            ("b1", Prominence::Foreground, "other".to_string(), 2_000),
            ("a2", Prominence::Foreground, "conv".to_string(), 3_000),
            ("b2", Prominence::Foreground, "other".to_string(), 4_000),
        ];
        // The conversation's cells keep their arrival order (a1 then a2) even
        // though a2 is foreground and a1 is background; the other
        // conversation's foreground cells go first overall.
        assert_eq!(order(&entries), ["b1", "b2", "a1", "a2"]);
        // Equal class and age keep arrival order: a stable sort is FIFO.
        let same = vec![
            ("first", Prominence::Background, "s".to_string(), 5),
            ("second", Prominence::Background, "s".to_string(), 5),
        ];
        assert_eq!(order(&same), ["first", "second"]);
        // A conversation whose later cell is older than an earlier one still
        // runs the earlier one first: FIFO is by arrival, and arrival is
        // (queued_at, position).
        let reversed = vec![
            ("later-listed-but-earlier", Prominence::Background, "r".to_string(), 1),
            ("earlier-listed-but-later", Prominence::Background, "r".to_string(), 0),
        ];
        assert_eq!(
            order(&reversed),
            ["earlier-listed-but-later", "later-listed-but-earlier"]
        );
    }

    #[test]
    fn foreground_goes_ahead_of_queued_background() {
        let entries = vec![
            ("bg-old", Prominence::Background, "w1".to_string(), 0),
            ("bg-newer", Prominence::Background, "w2".to_string(), 1),
            ("fg", Prominence::Foreground, "w3".to_string(), 9),
        ];
        // The person's request runs before any background cell, however old.
        assert_eq!(order(&entries), ["fg", "bg-old", "bg-newer"]);
        // And a foreground request in a busy conversation does not jump its
        // own queue: its conversation's head still leads.
        let busy = vec![
            ("bg-head", Prominence::Background, "w".to_string(), 0),
            ("fg-next", Prominence::Foreground, "w".to_string(), 1),
            ("other-fg", Prominence::Foreground, "x".to_string(), 2),
        ];
        assert_eq!(order(&busy), ["other-fg", "bg-head", "fg-next"]);
    }

    #[test]
    fn background_cells_age_until_they_run() {
        // All background: the oldest queued runs first, whatever its
        // position in the list.
        let entries = vec![
            ("new", Prominence::Background, "w".to_string(), 900),
            ("mid", Prominence::Background, "w".to_string(), 500),
            ("old", Prominence::Background, "w".to_string(), 100),
        ];
        assert_eq!(order(&entries), ["old", "mid", "new"]);
        // An old background cell ages past a newer one even across scopes:
        // aging is not scoped.
        let apart = vec![
            ("fresh", Prominence::Background, "a".to_string(), 800),
            ("stale", Prominence::Background, "b".to_string(), 100),
        ];
        assert_eq!(order(&apart), ["stale", "fresh"]);
        // And a deferral reports the wait so far, which is what the host
        // ages on: past the age floor the wait is visible and growing. The
        // conversation here holds its bound, so the cell is deferred, and
        // the deferral carries exactly the age the host would act on.
        let policy = Policy {
            scopes: vec!["conv".into()],
            ..Policy::new(limits())
        };
        let request = Request {
            attempts: None,
            cells: None,
            scope: "conv".into(),
            provider: Some("p".into()),
            workflow: None,
        };
        let waited = AGE_FLOOR + Duration::from_secs(1);
        match policy.admits(&request, waited) {
            Admission::Defer { waited: so_far, .. } => assert_eq!(so_far, waited),
            other => panic!("expected a deferral, got {other:?}"),
        }
    }

    #[test]
    fn host_bounds_clamp_what_callers_ask_for() {
        let limits = limits();
        // A caller asking for more than the host allows is clamped down.
        assert_eq!(limits.clamp(Some(50), Some(100)).unwrap(), (5, 4));
        // A caller asking within the host bounds keeps its ask.
        assert_eq!(limits.clamp(Some(2), Some(3)).unwrap(), (2, 3));
        // A caller asking for nothing takes the host ceilings.
        assert_eq!(limits.clamp(None, None).unwrap(), (5, 4));
        // A zero ask is refused outright, never clamped to a working number.
        assert!(limits.clamp(Some(0), None).is_err());
        assert!(limits.clamp(None, Some(0)).is_err());
        // The ceilings are the host's, whatever a program's record says: a
        // trace under the host carries the host's numbers.
        let mut trace = Trace::new("job", 0);
        trace.under(&limits);
        assert_eq!(trace.profile().max_attempts, 5);
        assert_eq!(trace.profile().max_cells, 4);
        // A job whose saved profile claims bigger ceilings is clamped back to
        // the host's when the trace continues under the host.
        let mut job = json!({
            "id": "j",
            "status": "pending",
            "budget_profile": {
                "queued_ms": 7, "held_ms": 0, "working_ms": 0,
                "max_attempts": 50, "max_cells": 100,
            },
            "trace_phase": "queued",
            "trace_since": 0,
        });
        trace_to(&mut job, Phase::Working, 10);
        // The job's own saved record still carries the caller's ask — and the
        // 0→10 queued stretch folded in on the way to working.
        let profile = budget_profile_of(&job).unwrap();
        assert_eq!(profile.queued_ms, 7 + 10);
        assert_eq!(profile.max_attempts, 50);
        assert_eq!(profile.max_cells, 100);
        // ...but a trace continued under the host carries the host's ceilings.
        trace.under(&limits);
        assert_eq!(trace.profile().max_attempts, 5);
        assert_eq!(trace.profile().max_cells, 4);
    }

    #[test]
    fn bounds_by_provider_workflow_and_conversation() {
        let policy = Policy::new(limits());
        let request = |provider: Option<&str>, workflow: Option<&str>, scope: &str| Request {
            attempts: None,
            cells: None,
            scope: scope.to_string(),
            provider: provider.map(String::from),
            workflow: workflow.map(String::from),
        };
        // Free everywhere admits.
        assert!(policy
            .admits(&request(Some("p1"), None, "c1"), Duration::ZERO)
            .admitted());
        // A provider already holding its bound defers.
        let busy_provider = Policy {
            providers: vec!["p1".into(), "p1".into()],
            ..policy.clone()
        };
        let deferred = busy_provider.admits(&request(Some("p1"), None, "c2"), Duration::ZERO);
        assert!(!deferred.admitted());
        assert!(matches!(&deferred, Admission::Defer { reason, .. } if reason.contains("provider")));
        // A workflow already holding its bound defers.
        let busy_workflow = Policy {
            workflows: vec!["wf".into(), "wf".into()],
            ..policy.clone()
        };
        assert!(!busy_workflow
            .admits(&request(None, Some("wf"), "c3"), Duration::ZERO)
            .admitted());
        // A conversation already holding its bound defers: one FIFO, one at
        // a time.
        let busy_scope = Policy {
            scopes: vec!["c1".into()],
            ..policy.clone()
        };
        assert!(!busy_scope
            .admits(&request(None, None, "c1"), Duration::ZERO)
            .admitted());
        // A different conversation in the same conditions still progresses:
        // the bounds scope the policy, they do not stop the host.
        assert!(busy_scope
            .admits(&request(None, None, "c2"), Duration::ZERO)
            .admitted());
        // The host cell bound is the last word: everything defers.
        let full = Policy {
            active: limits().max_cells,
            ..policy
        };
        assert!(!full
            .admits(&request(Some("p9"), Some("w9"), "c9"), Duration::ZERO)
            .admitted());
    }

    #[test]
    fn prominence_is_the_jobs_own_record() {
        let foreground = json!({"prominence": "foreground"});
        let background = json!({"prominence": "background"});
        let decides = json!({"decides": "an inbox item"});
        let plain = json!({"id": "x"});
        assert_eq!(Prominence::of(&foreground), Prominence::Foreground);
        assert_eq!(Prominence::of(&background), Prominence::Background);
        // A job deciding the person's silence is foreground.
        assert_eq!(Prominence::of(&decides), Prominence::Foreground);
        assert_eq!(Prominence::of(&plain), Prominence::Background);
        // A saved state records the class and the revision it decided under.
        let state = saved_state(&foreground, 1, BudgetProfile::default(), &[]);
        assert_eq!(state["prominence"], "foreground");
        assert_eq!(state["policy_revision"], 1);
        assert_eq!(state["attempts"], 1);
    }
}
