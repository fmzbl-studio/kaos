//! `(* topic A)` — correcting what the record believes.
//!
//! The record is append-only and has no supersession: a finding contributed at
//! stage one and overturned at stage seven is still recalled at stage nine, at
//! full strength, because only *ties* break toward the newer line. A run that
//! changes its mind holds both beliefs and cannot tell you which it means.
//!
//! This is the operation that ends that, and it is the only one in the language
//! that makes evidence unreachable — so most of what is tested here is what it
//! declines to bury.

mod support;

use rebis_lang::{format, invert_syntax, orchestrate, parse, ExecutionEvent};
use support::{empty_record, ScriptedOracle};

fn recalls(record: &rebis_lang::Record, topic: &str) -> String {
    let found = record.recall(topic, 8, 1597);
    found.text(record)
}

#[test]
fn a_later_recall_returns_the_correction_and_not_what_it_replaced() {
    let oracle = ScriptedOracle::answers(&[
        Some("the retry queue drops messages on restart"),
        Some("the retry queue is fine; the bug is in the scheduler"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"("What is wrong?" (* "retry queue" "Look again."))"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    let recalled = recalls(&record, "retry queue");
    assert!(recalled.contains("scheduler"), "{recalled}");
    assert!(
        !recalled.contains("drops messages"),
        "the superseded belief is still being recalled: {recalled}"
    );
}

#[test]
fn it_does_not_bury_its_own_correction() {
    // The correction's answer reaches the topic too. Burying it would be the
    // easy bug, and it would look exactly like the form doing nothing.
    let oracle = ScriptedOracle::answers(&[
        Some("old belief about the parser"),
        Some("the parser is fine"),
    ]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"("state it" (* "parser" "correct it"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(
        recalls(&record, "parser").contains("is fine"),
        "the correction buried itself"
    );
}

#[test]
fn it_buries_only_what_the_topic_reaches_directly() {
    // Recall broadens one hop to FIND related evidence. Burying must not:
    // a supersession about the parser evicting lines about the tokenizer,
    // merely because the two co-occur, is a much worse failure than leaving a
    // near-miss behind.
    let oracle = ScriptedOracle::answers(&[
        Some("the parser and the tokenizer were rewritten together"),
        Some("the tokenizer handles unicode"),
        Some("the parser is fine now"),
    ]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"("a" "b" (* "parser" "c"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(
        recalls(&record, "tokenizer").contains("unicode"),
        "a line that shares no token with the topic was buried"
    );
}

#[test]
fn a_correction_that_declines_buries_nothing() {
    // Burying on `nothing` would delete the old belief and leave none at all.
    let oracle = ScriptedOracle::answers(&[Some("the parser is broken"), Some("nothing")]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"("state it" (* "parser" "try to correct it"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(
        recalls(&record, "parser").contains("broken"),
        "a declined correction should leave the record as it was"
    );
}

#[test]
fn what_was_buried_is_reported() {
    // The one operation that destroys reachability must say what it destroyed.
    let oracle =
        ScriptedOracle::answers(&[Some("the parser is broken"), Some("the parser is fine")]);
    let mut record = empty_record();
    let mut events = Vec::new();
    let _ = rebis_lang::orchestrate_with_observer(
        &parse(r#"("state it" (* "parser" "correct it"))"#).unwrap(),
        &mut record,
        &oracle,
        &mut |event| events.push(event.clone()),
    );
    let reported = events.iter().find_map(|event| match event {
        ExecutionEvent::Superseded { topic, buried } => Some((topic.clone(), buried.clone())),
        _ => None,
    });
    let (topic, buried) = reported.expect("a supersession must be reported");
    assert_eq!(topic, "parser");
    assert_eq!(buried, vec!["the parser is broken".to_string()]);
}

#[test]
fn burying_is_a_tombstone_so_the_trace_still_holds_it() {
    // Ids are indices and both Flashback and Concept carry them; deleting from
    // the middle would renumber everything after. The line stays, unreachable.
    let oracle =
        ScriptedOracle::answers(&[Some("the parser is broken"), Some("the parser is fine")]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"("state it" (* "parser" "correct it"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(
        record.len(),
        2,
        "the buried line is still there, just unreachable"
    );
    assert_eq!(record.raw(0), Some("the parser is broken"));
}

#[test]
fn inside_a_space_a_correction_is_discarded_with_everything_else() {
    // No rule needed: a space already runs against a clone.
    let oracle =
        ScriptedOracle::answers(&[Some("the parser is broken"), Some("the parser is fine")]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"("state it" {(* "parser" "correct it") nothing})"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(
        recalls(&record, "parser").contains("broken"),
        "a supersession inside a space must not reach the run's record"
    );
}

#[test]
fn it_round_trips_and_the_dual_reaches_its_body() {
    let source = r#"(* "parser" (-> "one" "two"))"#;
    assert_eq!(format(&parse(source).unwrap()), source);
    assert_eq!(
        format(&invert_syntax(&parse(source).unwrap())),
        r#"(* "parser" (<- "one" "two"))"#,
        "the topic has no orientation; the scope it holds over does"
    );
}

#[test]
fn it_needs_a_topic_and_something_to_correct() {
    assert!(parse(r#"(* "parser")"#).is_err());
    assert!(parse("(*)").is_err());
}
