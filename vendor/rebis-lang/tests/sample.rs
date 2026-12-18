//! `std/sample` — reading a set of numbers.
//!
//! The module exists because the numeric plane gained the pieces that were
//! missing for it: `[count]`, which is the one measure a fold cannot give you;
//! `[abs]`, which every distance-from-a-centre wants; and `[round]`, which is
//! how an exact plane produces a figure a report can carry.
//!
//! Two design claims are under test here as much as the arithmetic is.
//!
//! **Nothing is variadic, and nothing needed to be.** A macro's arity is fixed;
//! a mediator's is not. So the n-ary half of a statistic is written at the call
//! site, where `([sum] …)` and `([count] …)` already take as many branches as
//! you write, and these macros take quantities that are already folded. That is
//! why there is no `std-mean-of-three` here — the library already has twelve
//! arity-locked names in seven families, and this module refused to add more.
//!
//! **It is all free.** Every test below runs against an oracle with no answers
//! at all, so anything that fired would fail.

mod support;

use rebis_lang::{orchestrate, parse, Record, RuntimeDiagnostic};
use support::{empty_record, ScriptedOracle};

/// Evaluate one numeric expression with `std/sample` in scope, and prove
/// nothing fired.
fn value(expression: &str) -> Option<String> {
    let source = format!("((# std/sample) |{expression}|)");
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(&parse(&source).expect("parse"), &mut record, &oracle);
    assert!(
        oracle.prompts().is_empty(),
        "a statistic fired a model: {:?}",
        oracle.prompts()
    );
    assert!(
        run.diagnostics.is_empty(),
        "{expression} → {:?}",
        run.diagnostics
    );
    run.output
}

#[test]
fn a_mean_needs_the_count_a_fold_could_not_give_it() {
    // The whole shape: the sample is written once per mediator, and neither
    // the macro nor the caller has to know how many there are.
    assert_eq!(
        value("(std-mean ([sum] 2 4 9) ([count] 2 4 9))").as_deref(),
        Some("5")
    );
    // Any size, same call — which is what the arity-locked families cannot do.
    assert_eq!(
        value("(std-mean ([sum] 1 2) ([count] 1 2))").as_deref(),
        Some("3/2")
    );
    assert_eq!(
        value("(std-mean ([sum] 4 4 4 4 4 4 4) ([count] 4 4 4 4 4 4 4))").as_deref(),
        Some("4")
    );
}

/// Exactness is the reason the mean of 1 and 2 is `3/2` and not `1.5`. A run
/// that must be auditable cannot put a rounded figure in a trace and ask a
/// reader to accept it — but a report often wants one, so rounding is
/// requested at a grid the caller names.
#[test]
fn a_statistic_stays_exact_until_someone_asks_for_a_coarser_grid() {
    assert_eq!(value("(std-portion 1 3)").as_deref(), Some("1/3"));
    assert_eq!(
        value("(std-coarse (std-portion 1 3) 1)").as_deref(),
        Some("0")
    );
    assert_eq!(value("(std-percent 1 3)").as_deref(), Some("33"));
    // Three exact thirds assemble back to one. This is the property a budget
    // split has to have and a float does not.
    assert_eq!(
        value("([sum] (std-portion 1 3) (std-portion 1 3) (std-portion 1 3))").as_deref(),
        Some("1")
    );
}

#[test]
fn centre_and_spread() {
    assert_eq!(value("(std-midpoint 4 10)").as_deref(), Some("7"));
    // Unsigned, so the bounds may arrive either way round.
    assert_eq!(value("(std-spread 9 2)").as_deref(), Some("7"));
    assert_eq!(value("(std-spread 2 9)").as_deref(), Some("7"));
    assert_eq!(value("(std-deviation 2 5)").as_deref(), Some("3"));
    assert_eq!(value("(std-deviation 8 5)").as_deref(), Some("3"));
    assert_eq!(
        value("(std-typical-gap ([sum] 3 1 4) ([count] 3 1 4))").as_deref(),
        Some("8/3")
    );
}

/// Normalisation deliberately does not clamp. A value outside its range gives
/// a figure outside 0–1, which is information; clamping would hide it.
#[test]
fn scaling_reports_the_outside_of_a_range_rather_than_hiding_it() {
    assert_eq!(value("(std-scaled 7 5 9)").as_deref(), Some("1/2"));
    assert_eq!(value("(std-scaled 5 5 9)").as_deref(), Some("0"));
    assert_eq!(value("(std-scaled 9 5 9)").as_deref(), Some("1"));
    assert_eq!(value("(std-scaled 11 5 9)").as_deref(), Some("3/2"));
    assert_eq!(value("(std-scaled 3 5 9)").as_deref(), Some("-1/2"));
}

/// The gate a single threshold cannot express: not above or below, but NEAR.
#[test]
fn nearness_is_a_gate_a_comparison_could_not_express() {
    assert_eq!(value("(std-within 103 100 5)").as_deref(), Some("1"));
    assert_eq!(value("(std-within 97 100 5)").as_deref(), Some("1"));
    assert_eq!(value("(std-within 107 100 5)").as_deref(), Some("0"));
    // Exactly at the tolerance is inside it.
    assert_eq!(value("(std-within 105 100 5)").as_deref(), Some("1"));
}

#[test]
fn classification_by_proximity_is_free_and_settles_ties_the_same_way_every_run() {
    assert_eq!(value("(std-nearer 4 5 9)").as_deref(), Some("1"));
    assert_eq!(value("(std-nearer 8 5 9)").as_deref(), Some("0"));
    // An exact tie answers 0, so the branch taken is reproducible.
    assert_eq!(value("(std-nearer 7 5 9)").as_deref(), Some("0"));
}

/// `std/committee` asks a model whether a panel agreed, and pays a call for
/// the answer. Where the branches can be counted, this settles it for nothing
/// — and asks whether ENOUGH agreed rather than whether any did.
#[test]
fn counting_agreement_replaces_a_gate_that_used_to_cost_a_call() {
    assert_eq!(value("(std-enough-agreed 3 2 1 0)").as_deref(), Some("1"));
    assert_eq!(value("(std-enough-agreed 1 2 1 0)").as_deref(), Some("0"));
    assert_eq!(value("(std-enough-agreed 2 2 1 0)").as_deref(), Some("1"));
}

/// Two modules defining one name shadow silently, and the only thing that
/// catches it is the loader reporting a count that disagrees with the source.
/// It caught two here — `std-share` and `std-agreed` were already taken, by
/// different questions — so both were renamed rather than shipped shadowing.
///
/// The load is otherwise pinned exactly: the checker currently reports these
/// type mismatches over the pathway/role declarations themselves, each one
/// confirmed against the declaration it names (`std/pathways.rebis`,
/// `std/roles.rebis`, `std/signals.rebis`, `std/gate.rebis`). Any diagnostic
/// beyond this list — in particular one accusing a definition of taking a
/// name that was already taken — fails here.
#[test]
fn the_names_this_module_did_not_take() {
    let source = "((# std) (std-mean ([sum] 2 4) ([count] 2 4)))";
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    // One fragment per expected diagnostic, copied from the checker's own
    // rendering: the malformation, the three tag-shape conflicts, the four
    // role bodies that answer `Receipt` against another promise, the two
    // arity conflicts, the two split conditionals, and the `rr-ask` generic.
    let expected: &[&str] = &[
        "the codomain `(.. Decision Held)` is not a type",
        "tag `Gate` is used as a 2-factor product in one declaration and a 3-factor",
        "tag `Role` is used as a 3-factor product in one declaration and a 4-factor",
        "tag `Path` is used as a 2-factor product in one declaration and a 1-factor",
        "`rr-ask` is declared `Ask⟨!H, !R, !B⟩ → Receipt`, but its own body answers `!B`",
        "`rr-held` takes exactly 3 argument(s), but this call gives 4",
        "`rr-author` is declared `Role⟨!H, !Q, !L, !N⟩ → Account`, but its own body answers `Receipt`",
        "found `!B` when the condition holds and `!X` when it does not",
        "`rr-field` takes exactly 2 argument(s), but this call gives 3",
        "`rr-reviewer` is declared `Role⟨!H, !T, !P⟩ → Account`, but its own body answers `Receipt`",
        "`rr-mediator` is declared `Role⟨!H, !A, !B⟩ → Decision`, but its own body answers `Receipt`",
        "`rr-investigator` is declared `Role⟨!H, !T, !P⟩ → Account`, but its own body answers `Receipt`",
        "found `Decision` when the condition holds and `Held` when it does not",
        "`rr-resumed-run` is declared `Path⟨!H, !E⟩ → Decision`, but its own body answers `Account`",
    ];
    assert_eq!(
        run.diagnostics.len(),
        expected.len(),
        "the std load's diagnostic count moved; every new diagnostic is a regression or a fix: {:?}",
        run.diagnostics
    );
    let mut matched = vec![false; expected.len()];
    for diagnostic in &run.diagnostics {
        assert!(
            matches!(diagnostic, RuntimeDiagnostic::TypeMismatch { .. }),
            "an unexpected diagnostic kind joined the std load: {diagnostic:?}"
        );
        let hit = expected
            .iter()
            .enumerate()
            .find(|(index, fragment)| {
                !matched[*index] && diagnostic.to_string().contains(*fragment)
            });
        assert!(
            hit.is_some(),
            "a diagnostic outside the pinned list: {diagnostic:?}"
        );
        matched[hit.unwrap().0] = true;
    }
    assert!(
        matched.iter().all(|seen| *seen),
        "a pinned diagnostic vanished — the checker changed: {:?}",
        run.diagnostics
    );
}
