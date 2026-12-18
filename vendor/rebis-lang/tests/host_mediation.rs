//! A host may claim a mediator by name.
//!
//! Rebis judges a symbol mediator one way: round-trip holonomy onto the
//! mediator's own tokens, free, deterministic, and blind to anything outside
//! the run. That is the right default and it is not the only judgement worth
//! making. Counting how many branches agreed is arithmetic on the answers.
//! Handing each answer to a test suite is a fact about the world. Neither is
//! spellable with the 22 operators and neither is worth a twenty-third.
//!
//! So [`Mediation`] is a seam, not an operator. What these tests pin:
//!
//! - the default host declines everything, so **no existing program changes
//!   meaning** — the property that makes this additive rather than a phase-4
//!   style migration;
//! - a host that owns a name decides the square, and the trace says so;
//! - a refusal and a failure are different outcomes, because "the gate said no"
//!   and "there was no gate" must not look alike;
//! - a judgement costs no firing, whoever makes it.

use std::sync::Mutex;

use rebis_lang::{ExecutionEvent, Mediation, Oracle, Record};

/// An oracle that answers branches from a script and, optionally, owns a name.
struct Host {
    answers: Mutex<Vec<String>>,
    fired: Mutex<usize>,
    /// The word this host claims, and what it does with the branches.
    owns: Option<(String, Judgement)>,
}

#[derive(Clone)]
enum Judgement {
    /// The modal answer — the gate Rebis cannot spell and `myth` had.
    Vote,
    /// Positional: the first branch that came back.
    First,
    /// Nothing survives.
    RefuseAll,
    /// The host cannot run the gate at all.
    NoAuthority,
    /// A host bug: name a branch that was never shown.
    OutOfRange,
}

impl Host {
    fn new(answers: &[&str], owns: Option<(&str, Judgement)>) -> Self {
        Self {
            answers: Mutex::new(answers.iter().rev().map(|a| (*a).to_string()).collect()),
            fired: Mutex::new(0),
            owns: owns.map(|(name, judgement)| (name.to_string(), judgement)),
        }
    }

    fn fired(&self) -> usize {
        *self.fired.lock().expect("not poisoned")
    }
}

impl Oracle for Host {
    fn fire(&self, _prompt: &str) -> Option<String> {
        *self.fired.lock().expect("not poisoned") += 1;
        self.answers.lock().expect("not poisoned").pop()
    }

    fn mediate(&self, mediator: &str, branches: &[String]) -> Mediation {
        let Some((name, judgement)) = &self.owns else {
            return Mediation::Declined;
        };
        // The head arrives as its symbols joined by spaces, so a host reads its
        // own name off the front and an argument off the tail.
        if mediator.split_whitespace().next() != Some(name.as_str()) {
            return Mediation::Declined;
        }
        match judgement {
            Judgement::Vote => {
                let mut best: Option<(usize, usize)> = None;
                for (index, branch) in branches.iter().enumerate() {
                    let count = branches.iter().filter(|other| *other == branch).count();
                    if best.is_none_or(|(seen, _)| count > seen) {
                        best = Some((count, index));
                    }
                }
                best.map_or(
                    Mediation::Refused {
                        why: "no branches".into(),
                    },
                    |(_, index)| Mediation::Chose(index),
                )
            }
            Judgement::First => branches.first().map_or(
                Mediation::Refused {
                    why: "no branches".into(),
                },
                |_| Mediation::Chose(0),
            ),
            Judgement::RefuseAll => Mediation::Refused {
                why: format!("no candidate passed `{mediator}`"),
            },
            Judgement::NoAuthority => Mediation::Failed {
                message: format!("`{mediator}` needs command authority; run with --allow-tools"),
            },
            Judgement::OutOfRange => Mediation::Chose(branches.len() + 3),
        }
    }
}

fn run(source: &str, host: &Host) -> rebis_lang::Orchestration {
    let expression = rebis_lang::parse(source).expect("parses");
    let mut record = Record::from_texts::<&str>(&[]);
    rebis_lang::orchestrate(&expression, &mut record, host)
}

// ── the property that makes this additive ───────────────────────────────────

#[test]
fn a_host_that_owns_nothing_changes_nothing() {
    // The whole migration argument in one test. `[consensus]` means today what
    // it meant before the seam existed, on a host that has not implemented it.
    let source = r#"([consensus] "alpha" "beta")"#;
    let scored = run(
        source,
        &Host::new(&["the consensus is alpha", "unrelated"], None),
    );

    assert!(
        scored
            .events
            .iter()
            .any(|event| matches!(event, ExecutionEvent::MediatorResolved { .. })),
        "the calculus must still be the judge: {:?}",
        scored.events
    );
    assert!(
        !scored
            .events
            .iter()
            .any(|event| matches!(event, ExecutionEvent::MediatorHosted { .. })),
        "no host claimed this square"
    );
}

#[test]
fn a_name_the_host_does_not_own_is_still_the_calculus() {
    // A host owning `check` must not accidentally acquire `merger`. That host
    // refuses everything it owns, so if the name leaked the square would answer
    // nothing — and instead it answers what the calculus picks.
    let result = run(
        r#"([merger] "alpha" "beta")"#,
        &Host::new(
            &["a merger of the two", "unrelated"],
            Some(("check", Judgement::RefuseAll)),
        ),
    );
    assert_eq!(result.output.as_deref(), Some("a merger of the two"));
    assert!(result
        .events
        .iter()
        .any(|event| matches!(event, ExecutionEvent::MediatorResolved { .. })));
    assert!(!result
        .events
        .iter()
        .any(|event| matches!(event, ExecutionEvent::MediatorHosted { .. })));
}

// ── the three gates the language could not spell ────────────────────────────

#[test]
fn a_host_can_count_ballots() {
    // Self-consistency: the gate with a measured number behind it, and the one
    // a symbol mediator cannot express because it scores similarity to the
    // mediator's own words rather than agreement between branches.
    let host = Host::new(&["42", "7", "42", "42"], Some(("vote", Judgement::Vote)));
    let result = run(r#"([vote] "q" "q" "q" "q")"#, &host);

    assert_eq!(result.output.as_deref(), Some("42"));
    assert_eq!(
        host.fired(),
        4,
        "the branches, and nothing for the judgement"
    );
}

#[test]
fn a_host_can_be_positional() {
    let host = Host::new(&["first back", "second"], Some(("first", Judgement::First)));
    let result = run(r#"([first] "q" "q")"#, &host);
    assert_eq!(result.output.as_deref(), Some("first back"));
}

#[test]
fn a_gate_that_refuses_everything_answers_nothing_and_is_not_an_error() {
    // The shape abstention needs: the work was done, the gate did not pass it,
    // and that is a legible outcome rather than a failure.
    let host = Host::new(
        &["a patch", "another patch"],
        Some(("check", Judgement::RefuseAll)),
    );
    let result = run(r#"([check] "q" "q")"#, &host);

    assert_eq!(result.output, None, "no branch survived the gate");
    assert!(
        result.diagnostics.is_empty(),
        "a refusal is not a diagnostic: {:?}",
        result.diagnostics
    );
    let refusal = result.events.iter().find_map(|event| match event {
        ExecutionEvent::MediatorHosted { name, result, why } => Some((name, result, why)),
        _ => None,
    });
    let (name, chosen, why) = refusal.expect("the trace records who refused");
    assert_eq!(name, "check", "the head reaches the host as written");
    assert_eq!(*chosen, None);
    assert!(why.contains("passed"), "and why: {why}");
}

#[test]
fn a_gate_the_run_may_not_use_is_a_diagnostic_not_a_silent_answer() {
    // R7. A program naming a gate it holds no authority for must be refused
    // loudly. The dangerous failure is the quiet one: a square that answers as
    // though it had been verified when nothing verified it.
    let host = Host::new(
        &["a patch", "another"],
        Some(("check", Judgement::NoAuthority)),
    );
    let result = run(r#"([check] "q" "q")"#, &host);

    assert_eq!(result.output, None);
    let reported = result
        .diagnostics
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" · ");
    assert!(
        reported.contains("authority"),
        "the refusal must say why: {reported}"
    );
    assert!(
        !result
            .events
            .iter()
            .any(|event| matches!(event, ExecutionEvent::MediatorHosted { .. })),
        "a gate that could not run judged nothing"
    );
}

#[test]
fn a_host_that_names_a_branch_it_never_saw_is_reported() {
    let host = Host::new(&["a", "b"], Some(("check", Judgement::OutOfRange)));
    let result = run(r#"([check] "q" "q")"#, &host);

    assert_eq!(result.output, None);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.to_string().contains("chose branch")),
        "{:?}",
        result.diagnostics
    );
}

// ── the invariant the seam must not cost ────────────────────────────────────

#[test]
fn a_hosted_judgement_fires_nothing() {
    // Cost readability, which is the claim the whole language exists to make.
    // Four written prompts, four firings, whoever judges them.
    for owner in [
        None,
        Some(("vote", Judgement::Vote)),
        Some(("vote", Judgement::RefuseAll)),
    ] {
        let host = Host::new(&["a", "a", "b", "a"], owner);
        run(r#"([vote] "q" "q" "q" "q")"#, &host);
        assert_eq!(host.fired(), 4);
    }
}

#[test]
fn the_square_still_fires_every_branch_before_the_gate_sees_it() {
    // A gate cannot be a way of not paying for the branches: they have already
    // run by the time it is asked, which is what makes the price readable off
    // the page rather than dependent on what the gate decides.
    let host = Host::new(
        &["one", "two", "three"],
        Some(("check", Judgement::RefuseAll)),
    );
    let result = run(r#"([check] "a" "b" "c")"#, &host);
    assert_eq!(host.fired(), 3);
    assert_eq!(result.firings.len(), 3);
    assert_eq!(result.output, None);
}
