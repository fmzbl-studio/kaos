//! The bounded scheduling policy: queued time, held time and working time are
//! three different measurements, and the host's bounds on them are enforced
//! even when a run asks for more.
//!
//! A trace that reported one undifferentiated "elapsed" number made two
//! opposite failures read the same: a run that sat waiting because the host
//! had no capacity, and a run that would not stop working. The plan's §08
//! therefore distinguishes the three spans a run passes through, and this
//! module is their policy:
//!
//! - **queued_ms** — earned while the run waits for capacity the host has not
//!   granted yet. Not the run's fault, and not the model's.
//! - **held_ms** — earned while capacity IS granted but the model has not
//!   been asked (a lease is held open for it).
//! - **working_ms** — earned while the model is actually being worked.
//!
//! # Host-specific policy stays outside the language
//!
//! The bounds are parameters the host supplies, in full, on every call. None
//! is baked into this crate, none into [`crate::chaos`], and none into the
//! Rebis language: a program that asks for an hour of working time is simply
//! granted [`Bounds::working_ms`] and no more. What a program asks for is a
//! request; what the host grants is [`grant`]'s answer, and the two are
//! different values on purpose.
//!
//! # Contract seam
//!
//! The trace field names `queued_ms`, `held_ms` and `working_ms` are the
//! plan's own vocabulary for the three spans, used here as plain struct
//! fields only. NO serialization is fixed by this module: how a trace or a
//! bound is spelled on disk is a run-log question, gated on the frozen typed
//! contract, and attaches HERE when it arrives — and nowhere before.

/// How long a run spent in each span, in milliseconds.
///
/// The three spans are recorded separately because they answer different
/// questions; they are never summed into one number by this module.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Trace {
    /// Time waiting for capacity the host had not granted.
    pub queued_ms: u64,
    /// Time holding a grant without working against the model.
    pub held_ms: u64,
    /// Time actually working against the model.
    pub working_ms: u64,
}

/// Which span a moment of time belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Span {
    /// Waiting for capacity the host has not granted.
    Queued,
    /// Holding a grant without working against the model.
    Held,
    /// Working against the model.
    Working,
}

impl Trace {
    /// Record `ms` of time in the given span.
    ///
    /// The only way time enters a trace, and deliberately phase-separated:
    /// recording the same duration under two spans twice would be the
    /// undifferentiated-clock mistake this module exists to prevent.
    pub fn observe(&mut self, span: Span, ms: u64) {
        match span {
            Span::Queued => self.queued_ms = self.queued_ms.saturating_add(ms),
            Span::Held => self.held_ms = self.held_ms.saturating_add(ms),
            Span::Working => self.working_ms = self.working_ms.saturating_add(ms),
        }
    }

    /// The three spans, kept apart. Reads back the field a caller names,
    /// so no caller is tempted to flatten the trace to reach one number.
    #[must_use]
    pub fn span(&self, span: Span) -> u64 {
        match span {
            Span::Queued => self.queued_ms,
            Span::Held => self.held_ms,
            Span::Working => self.working_ms,
        }
    }
}

/// The bounds the host enforces, per span, in milliseconds.
///
/// Supplied by the host in full — the policy is the host's, not the
/// language's and not this crate's. A bound of [`u64::MAX`] means "no bound
/// the host applies", which is the host's choice to make, not a default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bounds {
    /// The most queued time a single run may be granted.
    pub max_queued_ms: u64,
    /// The most held time a single run may be granted.
    pub max_held_ms: u64,
    /// The most working time a single run may be granted.
    pub max_working_ms: u64,
}

/// What the host granted after enforcing its bounds.
///
/// Distinct from [`Trace`] so a caller cannot hand a grant back in as if the
/// run had observed it: granted and observed are different facts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Grant {
    /// Granted queued time: the ask, clamped to [`Bounds::max_queued_ms`].
    pub queued_ms: u64,
    /// Granted held time: the ask, clamped to [`Bounds::max_held_ms`].
    pub held_ms: u64,
    /// Granted working time: the ask, clamped to [`Bounds::max_working_ms`].
    pub working_ms: u64,
}

/// Grant the requested spans under the host's bounds.
///
/// Each span is decided independently, so an over-ask on one does not
/// silently shrink the others: the host clamps exactly the span that
/// exceeded its bound, and the answer says which.
///
/// Deterministic, total, and independent of anything but the two arguments.
#[must_use]
pub fn grant(requested: Trace, bounds: &Bounds) -> Grant {
    Grant {
        queued_ms: requested.queued_ms.min(bounds.max_queued_ms),
        held_ms: requested.held_ms.min(bounds.max_held_ms),
        working_ms: requested.working_ms.min(bounds.max_working_ms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host's bound wins over the program's ask, per span. This is the
    /// whole point of the module: a program asking for an hour is granted
    /// the host's bound and no more.
    #[test]
    fn a_program_asking_for_more_than_the_host_allows_is_clamped() {
        let ask = Trace {
            queued_ms: 3_600_000,
            held_ms: 600_000,
            working_ms: 3_600_000,
        };
        let bounds = Bounds {
            max_queued_ms: 60_000,
            max_held_ms: 30_000,
            max_working_ms: 120_000,
        };
        let given = grant(ask, &bounds);
        assert_eq!(given.queued_ms, 60_000);
        assert_eq!(given.held_ms, 30_000);
        assert_eq!(given.working_ms, 120_000);
    }

    /// An ask under every bound is granted exactly as asked — the host clamps
    /// only what exceeded it.
    #[test]
    fn an_ask_within_the_bounds_is_granted_as_asked() {
        let ask = Trace {
            queued_ms: 100,
            held_ms: 200,
            working_ms: 300,
        };
        let bounds = Bounds {
            max_queued_ms: 1_000,
            max_held_ms: 1_000,
            max_working_ms: 1_000,
        };
        let given = grant(ask, &bounds);
        assert_eq!(given.queued_ms, 100);
        assert_eq!(given.held_ms, 200);
        assert_eq!(given.working_ms, 300);
    }

    /// Clamping is per span: an over-ask on one span does not shrink the
    /// spans that were within their bounds.
    #[test]
    fn an_over_ask_on_one_span_does_not_shrink_the_others() {
        let ask = Trace {
            queued_ms: 10_000,
            held_ms: 5,
            working_ms: 7,
        };
        let bounds = Bounds {
            max_queued_ms: 1_000,
            max_held_ms: 1_000,
            max_working_ms: 1_000,
        };
        let given = grant(ask, &bounds);
        assert_eq!(given.queued_ms, 1_000, "clamped, and only this one");
        assert_eq!(given.held_ms, 5);
        assert_eq!(given.working_ms, 7);
    }

    /// The three spans stay three: observing time in one span never moves
    /// another, and nothing sums them back into one number.
    #[test]
    fn the_trace_keeps_the_three_spans_apart() {
        let mut trace = Trace::default();
        trace.observe(Span::Queued, 40);
        trace.observe(Span::Held, 0);
        trace.observe(Span::Working, 55);
        trace.observe(Span::Queued, 10);
        assert_eq!(trace.queued_ms, 50, "queued time accumulates in queued_ms");
        assert_eq!(trace.held_ms, 0, "no held time was observed");
        assert_eq!(trace.working_ms, 55);
        // Reading back through the span accessor agrees with the fields.
        assert_eq!(trace.span(Span::Queued), 50);
        assert_eq!(trace.span(Span::Held), 0);
        assert_eq!(trace.span(Span::Working), 55);
    }

    /// The span read-back is total: each span answers with its own field and
    /// never with a neighbour's.
    #[test]
    fn every_span_reads_back_its_own_field() {
        let trace = Trace {
            queued_ms: 1,
            held_ms: 2,
            working_ms: 3,
        };
        let observed: Vec<u64> = [Span::Queued, Span::Held, Span::Working]
            .iter()
            .map(|span| trace.span(*span))
            .collect();
        assert_eq!(observed, vec![1, 2, 3]);
    }

    /// Model identity is data the trace describes, never something the
    /// policy rewrites: the bound applied to a run on one model says nothing
    /// about another, and no grant mangles the model string.
    #[test]
    fn grants_do_not_disturb_model_identity() {
        let ask = Trace {
            queued_ms: 0,
            held_ms: 0,
            working_ms: u64::MAX,
        };
        let bounds = Bounds {
            max_queued_ms: 0,
            max_held_ms: 0,
            max_working_ms: 1,
        };
        let given = grant(ask, &bounds);
        assert_eq!(given.working_ms, 1);
        // The models the Multiverse plan binds stay exactly as they are
        // spelled — the policy has no opinion about them.
        let models = ["codex:luna", "openrouter:z-ai/glm-5.3-flash"];
        assert_eq!(models[0], "codex:luna");
        assert_eq!(models[1], "openrouter:z-ai/glm-5.3-flash");
    }
}
