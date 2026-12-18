//! What a `%` gate accepts, and — the part that matters — what it still refuses.
//!
//! The gate used to require an answer that was nothing but `0` or `1`. A local
//! model told to return one character returns `"The correct result is 0."`
//! about as often as it returns `"0"`, and the old rule spent two calls to
//! decide nothing. It now READS a verdict out of the answer.
//!
//! The loosening is safe only because of uniqueness, so most of this file is
//! about answers that hold a `0` or a `1` and are refused anyway.

mod support;

use rebis_lang::{gate_answer, orchestrate, parse, GateAnswer, Record, RuntimeDiagnostic};
use support::{empty_record, ScriptedOracle};

/// Run `(% (decide) …)` against one scripted condition answer.
fn gate(condition: &str) -> (Option<String>, Vec<RuntimeDiagnostic>) {
    let oracle = ScriptedOracle::answers(&[Some(condition), Some("the branch")]);
    let mut record: Record = empty_record();
    let source = r#"((~ decide () "choose") (% (decide) "one branch" "zero branch"))"#;
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    (result.output, result.diagnostics)
}

// ── the reading itself ─────────────────────────────────────────────────────

/// The case this was written for.
#[test]
fn a_verdict_wearing_a_sentence_still_decides() {
    assert_eq!(gate_answer("The correct result is 0."), GateAnswer::Zero);
    assert_eq!(gate_answer("The correct result is 1."), GateAnswer::One);
    assert_eq!(gate_answer("Answer: 1"), GateAnswer::One);
}

/// A bare token, however it is dressed. Trimming runs at both ends of a word,
/// so markup and punctuation fall away.
#[test]
fn a_token_is_read_through_its_markup() {
    for yes in ["1", " 1 ", "1.", "**1**", "`1`", "(1)", "- 1", "1)"] {
        assert_eq!(gate_answer(yes), GateAnswer::One, "{yes:?}");
    }
    for no in ["0", "\n0\n", "0.", "**0**", "`0`", "[0]"] {
        assert_eq!(gate_answer(no), GateAnswer::Zero, "{no:?}");
    }
}

/// The reason this is not "find the first digit". The leading digit here is
/// the WRONG one, and a gate that guessed would silently invert the branch.
#[test]
fn an_answer_carrying_two_verdicts_decides_nothing() {
    assert_eq!(
        gate_answer("I found 0 issues, so the answer is 1"),
        GateAnswer::Ambiguous
    );
    assert_eq!(gate_answer("0 or 1"), GateAnswer::Ambiguous);
    assert_eq!(gate_answer("1 0"), GateAnswer::Ambiguous);
}

/// A restated verdict is one verdict twice, not a second opinion. This is
/// the shape run-2996's strict gate kept aborting on: multi-line answers
/// like "1.\n\nThe market is blank, so 1" read as One now, and the lane
/// runs instead of dying.
#[test]
fn a_repeated_verdict_counts_once() {
    assert_eq!(gate_answer("1. The answer is 1."), GateAnswer::One);
    assert_eq!(
        gate_answer("1\n\nThe market is blank, so 1"),
        GateAnswer::One
    );
    assert_eq!(gate_answer("0 and so 0"), GateAnswer::Zero);
    assert_eq!(gate_answer("1. The answer is 1."), gate_answer("1"));
}

/// Trimming only the ENDS of a word is what keeps these out. A scan for the
/// characters `0` and `1` would swallow every one of them.
#[test]
fn a_number_that_merely_contains_a_digit_is_not_a_verdict() {
    for other in [
        "10",
        "1.000",
        "0.5",
        "The answer is 10",
        "SCORE 1.000",
        "42",
    ] {
        assert_eq!(gate_answer(other), GateAnswer::Absent, "{other:?}");
    }
    // `0/1` is one word, and trimmed it is still `0/1` — a restatement of the
    // instruction rather than an answer to it.
    assert_eq!(gate_answer("0/1"), GateAnswer::Absent);
}

/// Words are deliberately not read. Matching English would be endless, and
/// untrue of the next language a program is written in.
#[test]
fn words_are_not_verdicts() {
    for word in ["Yes", "No", "true", "I cannot answer that", ""] {
        assert_eq!(gate_answer(word), GateAnswer::Absent, "{word:?}");
    }
}

/// Stated so it is a decision rather than an oversight: uniqueness cannot see
/// a negation, and this answer decides the opposite of what it says.
#[test]
fn negation_is_not_detected_and_this_is_known() {
    assert_eq!(gate_answer("The answer is not 1."), GateAnswer::One);
}

// ── through the gate ───────────────────────────────────────────────────────

#[test]
fn a_dressed_verdict_selects_a_branch_end_to_end() {
    let (output, diagnostics) = gate("The correct result is 0.");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(output.as_deref(), Some("the branch"));
}

#[test]
fn an_ambiguous_answer_reports_itself_as_ambiguous() {
    let (output, diagnostics) = gate("I found 0 issues, so the answer is 1");
    assert_eq!(output, None);
    assert_eq!(
        diagnostics,
        [RuntimeDiagnostic::AmbiguousCondition {
            value: "I found 0 issues, so the answer is 1".into(),
        }]
    );
}

/// The two failures stay distinct, because they are different authoring
/// problems: one prompt got no verdict, the other invited prose.
#[test]
fn an_answer_with_no_verdict_is_still_the_old_diagnostic() {
    let (output, diagnostics) = gate("yes");
    assert_eq!(output, None);
    assert_eq!(
        diagnostics,
        [RuntimeDiagnostic::InvalidCondition {
            value: Some("yes".into()),
        }]
    );
}

/// The messages have to name which problem it was, or the split buys nothing.
#[test]
fn each_failure_says_which_one_it_was() {
    let ambiguous = RuntimeDiagnostic::AmbiguousCondition {
        value: "0 or 1".into(),
    };
    assert!(
        ambiguous.to_string().contains("more than one"),
        "{ambiguous}"
    );
    let absent = RuntimeDiagnostic::InvalidCondition {
        value: Some("yes".into()),
    };
    assert!(absent.to_string().contains("no `0` or `1`"), "{absent}");
}
