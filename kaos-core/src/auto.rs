//! Full auto: a run or a turn that heals its own failures instead of stopping.
//!
//! Kaos already recovers from almost everything — a checkpoint journal that
//! replays every answered prompt, Fibonacci backoff on transient provider
//! failures, step ladders that grow rather than stop, an exit code that
//! distinguishes a sound refusal from a crash. What it did not have was
//! anything that USED all of that without a person present. A run whose child
//! fell over settled into a paused, resumable state and waited, correctly, for
//! somebody to press Resume. Overnight, that is a run that did nothing.
//!
//! This is the stance that presses it. Adopted before the work starts, it
//! means: grant the authority the work needs, and when a step fails in a way
//! that a retry could fix, retry it — from the journal, so the prompts that
//! already answered are not paid for twice — backing off along the sequence
//! and announcing every attempt, until the work finishes.
//!
//! # What it deliberately does not do
//!
//! It does not answer an `&` port. Every `&` is a question for a person, and a
//! stance that invented replies would not be automating the work but
//! fabricating its inputs — a program that asked "may I trade?" and was told
//! "yes" by its own supervisor. A run waiting on a port keeps waiting, and that
//! is not a failure to heal; it is the program working correctly. See
//! [`crate::nest`] and `kaos_workspace::rebis_inlet`.
//!
//! It does not retry an abstention. A gate that refused the work reached a
//! verdict, and re-running the same program to get a different answer is how a
//! guardrail becomes a formality. See [`crate::outcome`].
//!
//! It does not retry silently, and it is not free of a brake. The brake is the
//! BACKOFF rather than a count: it climbs the Fibonacci sequence and caps at a
//! minute, so a run that cannot be healed costs at most one attempt a minute
//! and announces every one of them in the stream. A count is available on top
//! of that — see [`budget`] — but it is not imposed by default, because the
//! child's own supervisor never gave up either and a stance that stopped in one
//! half and not the other was the same run behaving two ways.

use std::time::Duration;

/// The environment variable every surface reads and every child inherits.
///
/// One name, like [`crate::chaos::ENABLE_ENV`], and for the same reason: the
/// stance is adopted once and has to reach a whole process tree — a run, the
/// runs it opens beneath itself, the agents inside those — without each level
/// restating a flag.
pub const ENABLE_ENV: &str = "KAOS_AUTO";

/// How many times one piece of work may be healed before the budget is spent.
pub const ATTEMPTS_ENV: &str = "KAOS_AUTO_ATTEMPTS";

/// The default heal budget: none, meaning it does not stop.
///
/// It was six, which with the backoff below is a little over four minutes of
/// trying — sized against a transient provider error, on the argument that a
/// run which has failed six times is not unlucky but wrong.
///
/// That argument is sound and it was being made in the wrong place. The stance
/// already has a supervisor that never gives up: `--auto` sets
/// `KAOS_REBIS_RESTART`, and `restart_in_place` re-execs the run on a Fibonacci
/// ladder with no top, replaying the journal each time. So the CHILD's answer
/// to "how many attempts" has always been "as many as it takes", and the six
/// here applied only to the failures a frontend heals — a child that died
/// outright — with the result that the same run behaved differently depending
/// on which half of it noticed the failure. A background run that fell over
/// seven times overnight was left paused by the desk while the identical
/// foreground failure inside the child would have been retried indefinitely.
///
/// Unbounded is the honest reading of the stance, and the thing that actually
/// stops a runaway is the backoff, not the count: it caps at a minute, so an
/// unbounded auto run costs at most one attempt a minute and says so in the
/// stream every time. A bound is still available and still means what it said —
/// see [`budget`] — it is simply no longer imposed on somebody who asked for a
/// stance whose whole promise is not stopping.
pub const DEFAULT_ATTEMPTS: Option<usize> = None;

/// The values that spell "do not stop" in the budget setting.
const FOREVER: [&str; 5] = ["unlimited", "forever", "none", "infinite", "-1"];

/// Whether full auto is on for this process.
///
/// Environment first so a `--auto` flag or a parent's export wins, then the
/// config file, so the stance can be made durable without being unsettable for
/// one run.
#[must_use]
pub fn enabled() -> bool {
    match std::env::var(ENABLE_ENV) {
        Ok(raw) => crate::chaos::truthy(&raw),
        Err(_) => crate::config::value(ENABLE_ENV).is_some_and(|raw| crate::chaos::truthy(&raw)),
    }
}

/// The value to export to a child for a given stance.
///
/// Always export, never conditionally set — the same rule as the chaos stance:
/// a surface launching work with auto OFF must say so, or a stale export from
/// whatever launched IT leaks down and heals a run nobody asked to be healed.
#[must_use]
pub const fn export(on: bool) -> &'static str {
    if on {
        "1"
    } else {
        "0"
    }
}

/// One word for the stance, for status lines and run records.
#[must_use]
pub const fn label(on: bool) -> &'static str {
    if on {
        "auto"
    } else {
        "supervised"
    }
}

/// The heal budget in force, or `None` for "keep trying".
///
/// Environment first, then config, then [`DEFAULT_ATTEMPTS`] — the same order
/// as [`enabled`], and for the same reason. Three kinds of answer:
///
/// * a number: heal at most that many times. `0` is legitimate and means "do
///   not heal", which is reachable without changing the stance and is the
///   usable way to see whether the healing is what is going wrong.
/// * `unlimited`, `forever`, `none`, `infinite`, `-1`: do not stop.
/// * unset or unparseable: the default, which is also "do not stop".
#[must_use]
pub fn budget() -> Option<usize> {
    let Some(raw) = std::env::var(ATTEMPTS_ENV)
        .ok()
        .or_else(|| crate::config::value(ATTEMPTS_ENV))
    else {
        return DEFAULT_ATTEMPTS;
    };
    let raw = raw.trim();
    if raw.is_empty() || FOREVER.iter().any(|word| raw.eq_ignore_ascii_case(word)) {
        return None;
    }
    // An unparseable value falls back to the default rather than to zero: a
    // typo in a setting must not silently turn the stance off.
    raw.parse::<usize>().ok().or(DEFAULT_ATTEMPTS)
}

/// Whether one more heal is allowed, given how many have already been spent.
///
/// The comparison every caller was making by hand against [`attempts`], which
/// is the shape that made the unbounded case awkward to express at all.
#[must_use]
pub fn may_heal_again(spent: usize) -> bool {
    budget().is_none_or(|budget| spent < budget)
}

/// The budget as it should be shown beside a heal count.
///
/// `∞` rather than a very large number: the point of the unbounded stance is
/// that there is no number, and printing one invites somebody to plan around
/// it.
#[must_use]
pub fn budget_label() -> String {
    budget().map_or_else(|| "\u{221e}".to_string(), |budget| budget.to_string())
}

/// The configured bound, or [`usize::MAX`] when there is none.
///
/// Kept for callers that want one number to print or compare. Prefer
/// [`may_heal_again`] for the decision and [`budget_label`] for the display —
/// this one cannot distinguish "no bound" from "an enormous bound", which is
/// exactly the distinction a reader of a status line needs.
#[must_use]
pub fn attempts() -> usize {
    budget().unwrap_or(usize::MAX)
}

/// How long to wait before the `attempt`-th heal (1-based).
///
/// Fibonacci seconds — 1, 2, 3, 5, 8, 13, 21 — capped at a minute. The same
/// curve as the provider's own retry ladder, because it answers the same
/// question: a failure that will clear clears quickly, and one that will not
/// should stop being asked about so often. Capped because a heal that waits
/// five minutes is indistinguishable, to a person watching, from one that has
/// given up.
#[must_use]
pub fn backoff(attempt: usize) -> Duration {
    const CAP: u64 = 60;
    let (mut previous, mut current) = (1u64, 2u64);
    for _ in 1..attempt {
        (previous, current) = (current, previous.saturating_add(current));
    }
    Duration::from_secs(previous.min(CAP))
}

/// The macro-expansion ceiling one attempt is allowed, climbing the sequence.
///
/// A flat ceiling has to answer two questions at once and cannot. Set it low
/// and a genuinely deep program — a recursive `std-map` over a long list, a
/// macro that drives its own loop — dies against a limit that was protecting
/// nothing. Set it high and a runaway spends minutes before anything notices,
/// which is the case the budget exists for.
///
/// Climbing answers both, and it is the same restart argument `spiral` makes
/// about steps: the first attempt is short enough to catch non-termination
/// quickly, and each retry is φ more room than the last, so a program that was
/// merely deep gets what it needs on the second or third pass. It costs
/// nothing to be wrong at the bottom of the ladder, because the prompt journal
/// replays every answered call — a restart re-spends time, not money.
///
/// `attempt` is the restart count the supervisor carries between processes;
/// attempt 0 is the first run. Capped, because a ladder with no top is a
/// runaway with extra steps.
#[must_use]
pub fn expansions(base: usize, attempt: usize) -> usize {
    /// How many rungs the ladder has above its first. Five doublings-and-a-bit
    /// of `base` is already past any program anyone has written; past this the
    /// answer is not a bigger number, it is a different program.
    const RUNGS: usize = 6;
    let (mut previous, mut current) = (1usize, 1usize);
    for _ in 0..attempt.min(RUNGS) {
        (previous, current) = (current, previous.saturating_add(current));
    }
    base.saturating_mul(previous)
}

/// Whether a finished piece of work is worth healing, from its exit code.
///
/// Success is nothing to heal. An abstention is a verdict, not a failure — see
/// the module note. Everything else is a candidate: a crash, a kill, a spent
/// budget, a transport that never came back.
#[must_use]
pub fn heals(exit_code: i32) -> bool {
    exit_code != 0 && exit_code != crate::outcome::ABSTAINED_EXIT
}

/// One sentence explaining the stance, for a tooltip or a help line.
///
/// Kept here rather than in each frontend so the terminal app, the visual
/// editor and `--help` cannot drift into describing the same toggle three
/// different ways.
pub const AUTO_HINT: &str = "Full auto: authority is granted up front, and work that fails in a \
way a retry could fix is retried from its checkpoint \u{2014} backing off along the Fibonacci \
sequence, up to the heal budget \u{2014} instead of pausing for you. It never answers an `&` port \
and never retries a refused gate: a question for a person stays a question, and a verdict stays a \
verdict.";

#[cfg(test)]
mod tests {
    use super::*;

    /// Serializes the tests below that set `KAOS_AUTO_ATTEMPTS`.
    ///
    /// The variable is process-wide and `cargo test` runs this file's tests on
    /// separate threads of one process, so two of them setting it to different
    /// values at once is a real race rather than a hypothetical one — one
    /// test's `remove_var` lands between the other's set and its read. Not a
    /// defect in `budget`: a real process reads a setting it is not also
    /// rewriting from another thread.
    static BUDGET_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_stance_is_read_from_one_name_and_zero_means_off() {
        std::env::set_var(ENABLE_ENV, "1");
        assert!(enabled());
        // Explicitly off, which is what an unconditional export writes. A
        // surface that launched work with auto off must be able to SAY so.
        std::env::set_var(ENABLE_ENV, "0");
        assert!(!enabled());
        std::env::set_var(ENABLE_ENV, "");
        assert!(!enabled(), "empty is off, not unset");
        std::env::remove_var(ENABLE_ENV);
        assert_eq!(export(true), "1");
        assert_eq!(export(false), "0");
    }

    #[test]
    fn the_expansion_ceiling_climbs_the_sequence_and_stops_climbing() {
        let rungs: Vec<usize> = (0..8).map(|n| expansions(1000, n)).collect();
        assert_eq!(
            rungs,
            vec![1000, 1000, 2000, 3000, 5000, 8000, 13_000, 13_000],
            "the ladder is Fibonacci, and it has a top"
        );
        // The first attempt is the base, so nothing about an ordinary run
        // changes: a program that never restarts never climbs.
        assert_eq!(expansions(200_000, 0), 200_000);
        // And a ladder that overflowed would be a ceiling of nothing.
        assert_eq!(expansions(usize::MAX, 4), usize::MAX);
    }

    #[test]
    fn the_backoff_climbs_the_sequence_and_stops_climbing() {
        let seconds: Vec<u64> = (1..=7).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(seconds, vec![1, 2, 3, 5, 8, 13, 21]);
        assert_eq!(
            backoff(40).as_secs(),
            60,
            "a heal that waits five minutes looks like one that gave up"
        );
    }

    #[test]
    fn a_verdict_is_not_a_failure_to_heal() {
        assert!(!heals(0), "nothing to heal");
        assert!(
            !heals(crate::outcome::ABSTAINED_EXIT),
            "the gate reached a verdict; re-running for a better one is how a \
             guardrail becomes a formality"
        );
        assert!(heals(1), "a crash");
        assert!(heals(137), "a kill");
    }

    #[test]
    fn the_budget_is_readable_and_zero_is_a_real_answer() {
        let _guard = BUDGET_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::set_var(ATTEMPTS_ENV, "3");
        assert_eq!(budget(), Some(3));
        assert!(may_heal_again(2));
        assert!(!may_heal_again(3), "the third heal was the last one");
        std::env::set_var(ATTEMPTS_ENV, "0");
        assert_eq!(budget(), Some(0), "no healing, without changing the stance");
        assert!(!may_heal_again(0));
        std::env::set_var(ATTEMPTS_ENV, "not a number");
        assert_eq!(budget(), DEFAULT_ATTEMPTS, "nonsense falls back");
        std::env::remove_var(ATTEMPTS_ENV);
    }

    /// Explicit unlimited retries override a saved finite budget too.
    #[test]
    fn an_unbounded_stance_can_be_selected_and_still_be_bounded() {
        let _guard = BUDGET_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::set_var(ATTEMPTS_ENV, "unlimited");
        assert_eq!(budget(), None, "an explicit unlimited budget wins");
        assert!(may_heal_again(0));
        assert!(
            may_heal_again(9_000),
            "the ninth thousandth failure is still healed; the BACKOFF is what \
             bounds the spending, and it caps at a minute"
        );
        assert_eq!(budget_label(), "\u{221e}");
        for word in FOREVER {
            std::env::set_var(ATTEMPTS_ENV, word);
            assert_eq!(budget(), None, "{word} spells no bound");
        }
        std::env::set_var(ATTEMPTS_ENV, "2");
        assert_eq!(budget_label(), "2", "a bound still says which");
        assert!(!may_heal_again(2));
        std::env::remove_var(ATTEMPTS_ENV);
    }
}
