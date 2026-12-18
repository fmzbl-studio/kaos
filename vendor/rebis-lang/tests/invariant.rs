//! `(@ check A)` — a rule that holds across every arrow in a subtree.
//!
//! `+` reaches every prompt inside a scope; this reaches every ARROW. After
//! each stage the check runs with the pair as input and must answer exactly
//! `0` or `1`; a `0` stops the chain and is reported.
//!
//! It cannot be a macro, and that is the reason it exists as an operator: a
//! macro wraps a form, but it cannot reach into a chain the caller wrote and
//! instrument the arrows between its stages.

mod support;

use rebis_lang::{format, invert_syntax, orchestrate, parse, ExecutionEvent};
use support::{empty_record, ScriptedOracle};

#[test]
fn the_check_runs_at_every_arrow_and_sees_both_sides() {
    // Three stages, two edges, two checks.
    let oracle = ScriptedOracle::answers(&[
        Some("first"),
        Some("second"),
        Some("1"),
        Some("third"),
        Some("1"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(@ "Does it hold? 0 or 1." (-> "a" "b" "c"))"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    let prompts = oracle.prompts();
    let checks: Vec<&String> = prompts
        .iter()
        .filter(|prompt| prompt.contains("Does it hold?"))
        .collect();
    assert_eq!(checks.len(), 2, "two edges, two checks: {prompts:?}");
    assert!(checks[0].contains("RESULT 1:"), "{}", checks[0]);
    assert!(checks[0].contains("RESULT 2:"), "{}", checks[0]);
    assert!(
        !checks[0].contains("BEFORE"),
        "the runtime authored a label of its own: {}",
        checks[0]
    );
    assert!(
        checks[0].contains("first"),
        "the check saw what flowed in: {}",
        checks[0]
    );
    assert!(
        checks[0].contains("second"),
        "and what the stage answered: {}",
        checks[0]
    );
    assert_eq!(run.output.as_deref(), Some("third"));
}

#[test]
fn a_violation_stops_the_chain_and_is_reported() {
    // An invariant that reported and carried on would be a comment that costs
    // a model call.
    let oracle = ScriptedOracle::answers(&[
        Some("first"),
        Some("second"),
        Some("0"), // the first edge is refused
        Some("never runs"),
    ]);
    let mut record = empty_record();
    let mut events = Vec::new();
    let run = rebis_lang::orchestrate_with_observer(
        &parse(r#"(@ "Does it hold? 0 or 1." (-> "a" "b" "c"))"#).unwrap(),
        &mut record,
        &oracle,
        &mut |event| events.push(event.clone()),
    );

    assert!(run.output.is_none(), "a broken chain yields nothing");
    let broken = events.iter().any(|event| {
        matches!(event, ExecutionEvent::InvariantBroken { before, after }
            if before.contains("first") && after == "second")
    });
    assert!(broken, "the violated edge should be named: {events:?}");
    assert!(
        !oracle.prompts().iter().any(|p| p.contains("never runs")),
        "the chain continued past a violation"
    );
}

#[test]
fn a_check_that_answers_neither_is_the_same_failure_a_gate_reports() {
    let oracle = ScriptedOracle::answers(&[Some("first"), Some("second"), Some("maybe?")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(@ "Does it hold?" (-> "a" "b"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.output.is_none());
    assert!(
        !run.diagnostics.is_empty(),
        "prose from a rule decided nothing"
    );
}

#[test]
fn an_invariant_does_not_apply_inside_its_own_check() {
    // Otherwise checking an edge would check the check's edges, and so on. The
    // check here is itself a chain; without the guard this never terminates.
    let oracle = ScriptedOracle::answers(&[
        Some("first"),
        Some("second"),
        Some("looked at it"),
        Some("1"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(@ (-> "look" "verdict: 0 or 1") (-> "a" "b"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.output.as_deref(), Some("second"));
}

#[test]
fn a_subtree_with_no_arrows_costs_nothing() {
    let oracle = ScriptedOracle::answers(&[Some("only answer")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(@ "never asked" "just a prompt")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts().len(), 1, "no arrow, no check");
    assert_eq!(run.output.as_deref(), Some("only answer"));
}

#[test]
fn it_reaches_arrows_nested_below_it() {
    // The whole point: it instruments a chain the caller wrote, at any depth.
    let oracle = ScriptedOracle::answers(&[Some("a"), Some("b"), Some("1"), Some("c")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(@ "hold? 0 or 1" ((-> "one" "two") "after"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(
        oracle.prompts().iter().any(|p| p.contains("hold?")),
        "an arrow one level down was not checked: {:?}",
        oracle.prompts()
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
}

#[test]
fn it_round_trips_and_the_dual_reaches_its_body() {
    let source = r#"(@ "rule" (-> "one" "two"))"#;
    assert_eq!(format(&parse(source).unwrap()), source);
    assert_eq!(
        format(&invert_syntax(&parse(source).unwrap())),
        r#"(@ "rule" (<- "one" "two"))"#
    );
}

#[test]
fn it_needs_a_rule_and_a_scope() {
    assert!(parse(r#"(@ "rule")"#).is_err());
    assert!(parse("(@)").is_err());
}
