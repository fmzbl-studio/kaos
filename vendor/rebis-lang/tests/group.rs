//! `std/group` — symmetry, and the two things it costs.
//!
//! The module makes one claim that is worth testing separately from the
//! figures: the group acts in both planes, and in the numeric one the action
//! is exact and FREE. So the first half of this file runs with no model
//! available at all — anything that fired would fail — and the second half
//! counts firings, because a figure that quietly costs twice what its doc
//! comment says is a figure nobody can budget for.

mod support;

use rebis_lang::{orchestrate, parse, Record};
use support::{empty_record, ScriptedOracle};

/// Run with no model available. A passing assertion proves the form is free.
fn free(expression: &str) -> Option<String> {
    let source = format!("((# std/group) {expression})");
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(&parse(&source).expect("parse"), &mut record, &oracle);
    assert!(
        oracle.prompts().is_empty(),
        "a numeric-plane symmetry fired a model: {:?}",
        oracle.prompts()
    );
    run.output
}

/// Run with answers available, and return what was actually asked.
fn prompts(source: &str, answers: usize) -> Vec<String> {
    let scripted = vec![Some("ANSWER"); answers];
    let oracle = ScriptedOracle::answers(&scripted);
    let mut record: Record = empty_record();
    let _ = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    oracle.prompts()
}

// ── the representation that costs nothing ──────────────────────────────────

/// The relation the whole cycle rests on. Four quarter turns are the identity,
/// exactly — not judged, not approximated, and not paid for.
#[test]
fn four_quarter_turns_are_the_identity() {
    assert_eq!(
        free("(std-turn (std-turn (std-turn (std-turn |3|))))").as_deref(),
        Some("3")
    );
    // And no fewer. A half turn is negation, which is the same element `^` is.
    assert_eq!(free("(std-turn (std-turn |3|))").as_deref(), Some("-3"));
    assert_eq!(free("(std-half-turn |3|)").as_deref(), Some("-3"));
    assert_eq!(
        free("(std-half-turn (std-half-turn |3|))").as_deref(),
        Some("3")
    );
}

/// An involution, on a quantity that actually moves under it.
#[test]
fn conjugation_is_an_involution() {
    let z = "|($ 2 ([product] 3 i))|";
    assert_eq!(
        free(&format!("(std-conjugated {z})")).as_deref(),
        Some("2-3i")
    );
    assert_eq!(
        free(&format!("(std-conjugated (std-conjugated {z}))")).as_deref(),
        Some("2+3i")
    );
}

/// The norm is a homomorphism: it sends a product to a product. This is the
/// property that makes it a measure rather than a number.
#[test]
fn the_norm_multiplies() {
    let z = "($ 1 i)";
    let w = "($ 2 i)";
    let both = free(&format!("(std-norm-of |([product] {z} {w})|)"));
    let apart = free(&format!(
        "|([product] (std-norm-of |{z}|) (std-norm-of |{w}|))|"
    ));
    assert_eq!(both, apart, "N(zw) must equal N(z)N(w)");
    assert_eq!(both.as_deref(), Some("10"));
}

/// An involution splits what it acts on into the part it fixes and the part it
/// negates. Here that split is the two components, and it is exact.
#[test]
fn the_involution_splits_the_plane_in_two() {
    let z = "|($ 2 ([product] 3 i))|";
    assert_eq!(free(&format!("(std-flat-part {z})")).as_deref(), Some("2"));
    assert_eq!(
        free(&format!("(std-turned-part {z})")).as_deref(),
        Some("3")
    );
    // The fixed part is what conjugation leaves alone; the other changes sign.
    assert_eq!(
        free(&format!("(std-flat-part (std-conjugated {z}))")).as_deref(),
        Some("2")
    );
    assert_eq!(
        free(&format!("(std-turned-part (std-conjugated {z}))")).as_deref(),
        Some("-3")
    );
}

// ── the action on workings ─────────────────────────────────────────────────

/// The prelude the text-plane figures are exercised against. `louder` is a
/// one-argument caller macro that costs exactly one firing, so a figure's cost
/// is readable straight off the prompt count.
const PRELUDE: &str = r#"
(# std/group)
(~ louder (w) '($ ,w "!"))
"#;

/// An orbit is a fan-out: three readings, three firings, and the mediation is
/// free because the judge is a symbol.
#[test]
fn an_orbit_is_its_branches_and_nothing_else() {
    let asked = prompts(
        &format!(r#"({PRELUDE} (std-orbit-three settled louder "look"))"#),
        3,
    );
    assert_eq!(asked, vec!["look", "look!", "look!!"]);
}

/// The stabiliser question, at two firings. This is the cheapest useful thing
/// in the module and the one worth reaching for by default.
#[test]
fn asking_whether_a_transformation_is_ignored_costs_two_firings() {
    let asked = prompts(
        &format!(r#"({PRELUDE} (std-fixes settled louder "look"))"#),
        2,
    );
    assert_eq!(asked, vec!["look", "look!"]);
}

/// Conjugation by a framing. The frame reaches the prompt inside it and costs
/// nothing itself, so this is two firings for a question about robustness that
/// otherwise takes a human rereading the prompt.
#[test]
fn a_framing_conjugates_and_is_free_to_apply() {
    let asked = prompts(
        &format!(r#"({PRELUDE} (std-frame-invariant settled "As a skeptic. " "judge this"))"#),
        2,
    );
    assert_eq!(asked[0], "judge this");
    assert!(
        asked[1].starts_with("As a skeptic.") && asked[1].ends_with("judge this"),
        "the frame reaches the prompt inside it: {:?}",
        asked[1]
    );
}

/// The figure with no counterpart in std/geometry. Both orderings of the same
/// two stages, six firings, and the judge sees exactly two answers.
#[test]
fn a_commutator_runs_both_orderings() {
    let asked = prompts(
        &format!(r#"({PRELUDE} (std-commutator settled "shorten" "translate" "the report"))"#),
        6,
    );
    // A stage downstream of an arrow receives the transport labels too, so
    // compare the prompt each stage was written as rather than what it grew.
    let stems: Vec<&str> = asked
        .iter()
        .map(|p| p.split('\n').next().unwrap_or_default())
        .collect();
    assert_eq!(
        stems,
        vec![
            "the report",
            "shorten",
            "translate",
            "the report",
            "translate",
            "shorten",
        ],
        "both orderings start from the same material, in opposite order"
    );
}

/// Flatness is the expensive one, and the doc comment has to be right about
/// how expensive: the circuit's four plus three in each ordering.
#[test]
fn flatness_costs_what_it_says_it_costs() {
    let asked = prompts(
        &format!(r#"({PRELUDE} (std-flat settled "state it" "derive" "check"))"#),
        11,
    );
    assert_eq!(asked.len(), 10, "{asked:?}");
}
