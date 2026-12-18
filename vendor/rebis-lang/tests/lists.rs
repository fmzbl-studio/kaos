//! Lists, `,` in both directions, and anonymous `~`.
//!
//! The four phases that finish the Lisp, and none of them added a token. The
//! line in `REFERENCE.md` is the same line it was:
//!
//! ```text
//! ( ) [ ] { } | ~ # ' , $ ? ! * = & &: + @ ^ % / <> >< -> <- ; "
//! ```
//!
//! What changed is where things are legal and what they read as.

mod support;

use rebis_lang::{format, orchestrate, parse, Record};
use support::{empty_record, ScriptedOracle};

fn answer(source: &str) -> Option<String> {
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(
        oracle.prompts().is_empty(),
        "a list operation fired a model: {:?}",
        oracle.prompts()
    );
    run.output
}

fn with_list(expression: &str) -> Option<String> {
    answer(&format!("((# std/list) {expression})"))
}

// ── one shape for every list ───────────────────────────────────────────────

/// The blocker phase 2 sat on: `parse_group` read any group headed by a symbol
/// as an application, so `'(1 2 3)` was a call to `1` and a list's shape
/// depended on what its head happened to be.
///
/// Lisp draws the same distinction and draws it later — the reader always
/// builds a list, and only evaluation reads a leading symbol as a call. The
/// conversion moved to `normalize`, which already did it for `(,op ,x)`.
#[test]
fn a_quoted_group_is_a_list_whatever_its_head_is() {
    for source in [
        "'(1 2 3)",
        r#"'("a" "b")"#,
        "'(f x)",
        "'()",
        "'((1 2) (3 4))",
    ] {
        let parsed = parse(source).expect("parse");
        let printed = format(&parsed);
        assert_eq!(printed, source, "the shape must not change what prints");
        assert_eq!(parse(&printed).expect("reparse"), parsed);
    }
    // Unquoted, a leading symbol is still an application — nothing outside a
    // quote moved.
    assert!(format!("{:?}", parse("(f x)").expect("parse")).contains("Call"));
    assert!(format!("{:?}", parse("'(f x)").expect("parse")).contains("Compose"));
}

// ── the operators, over a third kind of value ──────────────────────────────

/// `$` is the monoid operation of whatever it is given: concatenation on text,
/// addition on quantity, append on lists — with `'()` as the identity.
#[test]
fn assembly_over_lists_is_append() {
    assert_eq!(with_list("($ '(1 2) '(3))").as_deref(), Some("(1 2 3)"));
    assert_eq!(
        with_list("($ '(1) '(2) '(3 4))").as_deref(),
        Some("(1 2 3 4)")
    );
    assert_eq!(with_list("($ '() '(1 2))").as_deref(), Some("(1 2)"));
    assert_eq!(with_list("($ '(1 2) '())").as_deref(), Some("(1 2)"));
}

/// **Every** operand has to be a list, or `$` is the text assembly it has
/// always been. Lifting a lone scalar so that `($ 1 '(2 3))` would cons was
/// tried and reverted: it makes `($ "list=" '(1 2 3))` append instead of
/// interpolate, and writing a list into a prompt is much the commoner thing.
#[test]
fn a_mixed_assembly_is_text() {
    let oracle = ScriptedOracle::answers(&[Some("ok")]);
    let mut record: Record = empty_record();
    let _ = orchestrate(
        &parse(r#"($ "list=" '(1 2 3))"#).expect("parse"),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts(), vec!["list=(1 2 3)".to_string()]);
}

/// `^` is an involution wherever it is written — orientation in the text
/// plane, sign in the numeric one, order over a list.
#[test]
fn inversion_over_lists_is_reversal_and_still_an_involution() {
    assert_eq!(with_list("(^ '(1 2 3))").as_deref(), Some("(3 2 1)"));
    assert_eq!(with_list("(^ (^ '(1 2 3)))").as_deref(), Some("(1 2 3)"));
    assert_eq!(with_list("(^ '())").as_deref(), Some("()"));
}

/// `+` frames, and a framing reaches everything INSIDE its scope rather than
/// the scope's answer. A list's insides are its elements.
#[test]
fn framing_over_a_list_reaches_its_elements() {
    assert_eq!(
        with_list("(+ 'tag '(a b))").as_deref(),
        Some("((tag a) (tag b))")
    );
    assert_eq!(with_list("(+ 'tag '())").as_deref(), Some("()"));
}

// ── `,` in both directions ─────────────────────────────────────────────────

/// `,` means *a list goes here* wherever it is written. At a call site it
/// spreads one into arguments; in a parameter list it gathers arguments back
/// into one. Same glyph, direction decided by position — which is how the
/// operators read across planes too.
#[test]
fn a_comma_gathers_where_a_name_is_bound_and_spreads_where_one_is_called() {
    // Gather.
    assert_eq!(
        answer("((~ f (,xs) ,xs) (f 1 2 3))").as_deref(),
        Some("(1 2 3)")
    );
    assert_eq!(answer("((~ f (,xs) ,xs) (f))").as_deref(), Some("()"));
    // Spread, into a fold.
    assert_eq!(answer("|([sum] ,'(2 4 9))|").as_deref(), Some("15"));
    // A gathering parameter is itself the request to spread, which is what
    // makes this work through a macro body — substitution consumes the comma,
    // so a list arriving from elsewhere has none left on it.
    assert_eq!(with_list("|(std-first '(7 8 9))|").as_deref(), Some("7"));
    assert_eq!(with_list("(std-rest '(7 8 9))").as_deref(), Some("(8 9)"));
}

#[test]
fn a_gathering_parameter_makes_arity_a_floor() {
    // Two required, any number after.
    assert_eq!(
        answer("((~ f (a b ,rest) ,rest) (f 1 2 3 4))").as_deref(),
        Some("(3 4)")
    );
    assert_eq!(
        answer("((~ f (a b ,rest) ,rest) (f 1 2))").as_deref(),
        Some("()")
    );
    // Below the floor is still an error.
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(
        &parse("((~ f (a b ,rest) a) (f 1))").expect("parse"),
        &mut record,
        &oracle,
    );
    // Caught by the type checker now, before the run, so the wording is
    // its own — "at least 2", the floor, rather than the evaluator's
    // "expected 2". Both name the same floor; only the phase changed.
    assert!(
        run.diagnostics
            .iter()
            .any(|d| d.to_string().contains("at least 2")),
        "{:?}",
        run.diagnostics
    );
}

#[test]
fn a_gathering_parameter_is_written_last_and_prints_as_written() {
    assert!(parse("(~ f (a ,rest) 1)").is_ok());
    assert!(parse("(~ f (,a b) 1)").is_err(), "it has to be last");
    assert!(parse("(~ f (a ,) 1)").is_err(), "it has to name something");
    let source = "(~ f (a ,rest) 1)";
    assert_eq!(format(&parse(source).expect("parse")), source);
}

// ── the crossings ──────────────────────────────────────────────────────────

#[test]
fn counting_reads_a_list_as_readily_as_it_reads_branches() {
    assert_eq!(answer("|([count] '(4 9 2 7))|").as_deref(), Some("4"));
    assert_eq!(answer("|([count] '())|").as_deref(), Some("0"));
    assert_eq!(answer("|([count] 4 9 2 7)|").as_deref(), Some("4"));
    assert_eq!(answer("|([empty] '())|").as_deref(), Some("1"));
    assert_eq!(answer("|([empty] '(1))|").as_deref(), Some("0"));
}

// ── free predicates over text ──────────────────────────────────────────────

/// Before this, `([same] "a" "a")` in the text plane fired BOTH branches and
/// then answered `InvalidCondition` — it paid two calls and produced nothing
/// usable. The names were already reserved on the numeric plane, so giving
/// them the same meaning here costs no vocabulary.
#[test]
fn comparing_text_is_free_and_exact() {
    assert_eq!(answer(r#"([same] "a" "a")"#).as_deref(), Some("1"));
    assert_eq!(answer(r#"([same] "a" "b")"#).as_deref(), Some("0"));
    assert_eq!(answer(r#"([less] "apple" "banana")"#).as_deref(), Some("1"));
    assert_eq!(answer(r#"([more] "banana" "apple")"#).as_deref(), Some("1"));
    // And the numeric plane's reading is untouched.
    assert_eq!(answer("|([same] 2 2)|").as_deref(), Some("1"));
}

#[test]
fn an_ordinary_mediator_still_fires() {
    let oracle = ScriptedOracle::answers(&[Some("a"), Some("b"), Some("chosen")]);
    let mut record: Record = empty_record();
    let _ = orchestrate(
        &parse(r#"(["judge these"] "a" "b")"#).expect("parse"),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts().len(), 3, "{:?}", oracle.prompts());
}

// ── anonymous `~` ──────────────────────────────────────────────────────────

/// Lambda needed no operator either. `~` may omit its name — a list after it
/// opens a parameter list, a word names the macro — and what it produces is a
/// VALUE, which phase 1 already built the kind for.
#[test]
fn an_anonymous_macro_is_a_value_that_can_be_named_and_called() {
    let oracle = ScriptedOracle::answers(&[Some("ANSWER")]);
    let mut record: Record = empty_record();
    let _ = orchestrate(
        &parse(r#"(= f (~ (v) ($ "got " ,v)) (f "x"))"#).expect("parse"),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts(), vec!["got x".to_string()]);
}

#[test]
fn a_lambda_applies_directly_in_both_planes() {
    // Written in operator position, which is how a Lisp calls one.
    assert_eq!(
        answer("|((~ (n) |([product] ,n ,n)|) 5)|").as_deref(),
        Some("25")
    );
    // And it gathers, like any other parameter list.
    assert_eq!(
        answer("(= f (~ (,xs) ,xs) (f 1 2 3))").as_deref(),
        Some("(1 2 3)")
    );
}

#[test]
fn an_anonymous_macro_prints_without_a_name_and_reparses() {
    for source in ["(~ (v) 1)", "(~ () 1)", "(~ (a ,rest) 1)"] {
        let parsed = parse(source).expect("parse");
        assert_eq!(format(&parsed), source);
        assert_eq!(parse(&format(&parsed)).expect("reparse"), parsed);
    }
    // Named macros are untouched.
    assert_eq!(format(&parse("(~ f (v) 1)").expect("parse")), "(~ f (v) 1)");
}

// ── the library ────────────────────────────────────────────────────────────

#[test]
fn std_list_is_written_in_rebis_and_costs_nothing() {
    assert_eq!(with_list("|(std-length '(1 2 3))|").as_deref(), Some("3"));
    assert_eq!(with_list("|(std-empty '())|").as_deref(), Some("1"));
    assert_eq!(
        with_list("(std-reversed '(1 2 3))").as_deref(),
        Some("(3 2 1)")
    );
    assert_eq!(
        with_list("(std-joined '(1) '(2 3))").as_deref(),
        Some("(1 2 3)")
    );
    assert_eq!(with_list("|(std-total '(2 4 9))|").as_deref(), Some("15"));
    assert_eq!(with_list("|(std-mean-of '(2 4 9))|").as_deref(), Some("5"));
    assert_eq!(with_list("|(std-largest '(2 9 4))|").as_deref(), Some("9"));
    assert_eq!(with_list("|(std-smallest '(2 9 4))|").as_deref(), Some("2"));
}

/// The mean of a list needs no arity, which is the thing `std/sample` could
/// not do: it takes a total and a count because there was no list to take.
#[test]
fn a_statistic_over_a_list_does_not_know_how_long_it_is() {
    assert_eq!(with_list("|(std-mean-of '(4))|").as_deref(), Some("4"));
    assert_eq!(with_list("|(std-mean-of '(1 2))|").as_deref(), Some("3/2"));
    assert_eq!(
        with_list("|(std-mean-of '(1 2 3 4 5 6 7))|").as_deref(),
        Some("4")
    );
}

// ── the three that build a list ────────────────────────────────────────────
//
// Phase 6 of `docs/PLAN_LISP.md`, and it did not need the `$` decision it was
// parked on. `[cons]` is a mediation, and a mediation runs its operands.

#[test]
fn cons_puts_a_value_on_the_front_of_a_list() {
    assert_eq!(answer(r"|([cons] 1 '())|").as_deref(), Some("(1)"));
    assert_eq!(answer(r"|([cons] 1 '(2 3))|").as_deref(), Some("(1 2 3)"));
    // It RUNS both operands — the whole reason a mediation can do what `$`
    // cannot.
    assert_eq!(
        answer(r"|([cons] ([sum] 1 1) '(3))|").as_deref(),
        Some("(2 3)")
    );
}

#[test]
fn cons_refuses_anything_but_a_list_to_go_on_the_front_of() {
    // A cons that lifted a lone scalar is the reading tried and reverted for
    // `$`: it makes `(cons '(1 2) '(3))` ambiguous between one list on the
    // front and two elements.
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(
        &parse(r"|([cons] 1 2)|").expect("parse"),
        &mut record,
        &oracle,
    );
    assert!(run.output.is_none());
    assert!(
        format!("{:?}", run.diagnostics).contains("needs a list"),
        "{:?}",
        run.diagnostics
    );
}

#[test]
fn map_applies_a_caller_to_every_element() {
    assert_eq!(
        with_list(r"((~ tenfold (v) '|([times] ,v 10)|) |(std-map tenfold 1 2 3)|)").as_deref(),
        Some("(10 20 30)")
    );
    // And a lambda, since a lambda is a value like any other caller.
    assert_eq!(
        with_list(r"|(std-map (~ (v) '|([sum] ,v 1)|) 1 2 3)|").as_deref(),
        Some("(2 3 4)")
    );
}

#[test]
fn filter_keeps_what_its_judge_answers_one_for() {
    assert_eq!(
        with_list(r"((~ over-two (v) '|([more] ,v 2)|) |(std-filter over-two 1 3 2 5)|)")
            .as_deref(),
        Some("(3 5)")
    );
}

#[test]
fn fold_reduces_a_list_to_one_answer() {
    assert_eq!(
        with_list(r"((~ added (x y) '|([sum] ,x ,y)|) |(std-fold added 1 2 3 4)|)").as_deref(),
        Some("10")
    );
}

#[test]
fn a_parameter_named_after_a_mediation_does_not_become_one() {
    // Mediator position is a NAME, not a hole — the language's own rule, that
    // a parameter reaches a body through `,` and a written name does not. It
    // was not being kept here, so a macro whose parameter happened to be
    // called `sum` turned `([sum] ,sum 2)` into `([5] 5 2)`.
    assert_eq!(
        answer(r"((~ c (sum) '|([sum] ,sum 2)|) |(c 5)|)").as_deref(),
        Some("7")
    );
    assert_eq!(
        answer(r"((~ c (a ,more) '|([count] ,more)|) |(c 1 2 3)|)").as_deref(),
        Some("2")
    );
    // And a judge passed through `,` still substitutes, which is how every
    // mediator in std is handed in.
    assert_eq!(
        answer(r"((~ pick (judge a b) '|([,judge] ,a ,b)|) |(pick max 3 7)|)").as_deref(),
        Some("7")
    );
}
