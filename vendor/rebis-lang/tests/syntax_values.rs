//! Syntax as a value — `'`, `'()`, and `eval` with no operator.
//!
//! `'` and `<>` have always PRODUCED syntax. The runtime discarded it, because
//! every value was a `String` — which is why `(= p '(1 2) p)` reported
//! `UnboundValue` and `($ "list=" '(1 2 3))` interpolated to `"list="`.
//!
//! Nothing here adds an operator or an `Expr` variant. One value kind exists
//! now, and the gaps close from the operators already written.

mod support;

use rebis_lang::{format, orchestrate, parse, Record};
use support::{empty_record, ScriptedOracle};

struct Run {
    output: Option<String>,
    prompts: Vec<String>,
    diagnostics: Vec<String>,
}

fn run(source: &str, answers: &[&str]) -> Run {
    let scripted: Vec<Option<&str>> = answers.iter().map(|a| Some(*a)).collect();
    let oracle = ScriptedOracle::answers(&scripted);
    let mut record: Record = empty_record();
    let outcome = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    Run {
        output: outcome.output,
        prompts: oracle.prompts(),
        diagnostics: outcome
            .diagnostics
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
    }
}

// ── the empty list ─────────────────────────────────────────────────────────

/// The floor. Without it no list recursion terminates — not `length`, not
/// `map`, not `filter` — because there is no base case to reach.
///
/// Dispatched by position, like the two planes: empty in quote position is the
/// empty list, and empty anywhere else stays the error it has always been,
/// because everywhere else it means nothing. No new glyph.
#[test]
fn the_empty_list_is_the_one_place_an_empty_group_is_legal() {
    assert!(parse("'()").is_ok(), "the empty list must parse");
    assert!(parse("()").is_err(), "a bare empty group is still nothing");
    assert!(parse("($ )").is_err(), "an empty assembly is still nothing");
    assert!(
        parse("([M])").is_err(),
        "an empty fold is still a fold of nothing"
    );
}

#[test]
fn the_empty_list_prints_and_reparses() {
    let parsed = parse("'()").expect("parse");
    assert_eq!(format(&parsed), "'()");
    assert_eq!(parse(&format(&parsed)).expect("reparse"), parsed);
    // And nested, where a list is most likely to appear.
    let inner = parse(r#"($ "e=" '())"#).expect("parse");
    assert_eq!(parse(&format(&inner)).expect("reparse"), inner);
}

// ── syntax is a value ──────────────────────────────────────────────────────

/// The probe that used to report `UnboundValue`: `'` produced syntax and the
/// runtime had nowhere to put it, so the binding never happened.
#[test]
fn a_quote_is_a_value_a_name_can_hold() {
    let run = run(r#"(= p '("hi") p)"#, &[]);
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.output.as_deref(), Some(r#"("hi")"#));
    // Nothing fired. Quoting is the operator that says "this is syntax, not
    // work", and holding syntax is not work either.
    assert!(run.prompts.is_empty(), "{:?}", run.prompts);
}

/// The other probe: a quoted form contributed nothing to an interpolation.
#[test]
fn syntax_interpolates_as_the_text_of_what_was_written() {
    assert_eq!(
        run(r#"($ "list=" '(1 2 3))"#, &["ok"]).prompts,
        vec!["list=(1 2 3)".to_string()]
    );
    assert_eq!(
        run(r#"($ "e=" '())"#, &["ok"]).prompts,
        vec!["e=()".to_string()]
    );
    // Through a binding, which is the same path a list will travel.
    assert_eq!(
        run(r#"(= p '(1 2 3) ($ "list=" p))"#, &["ok"]).prompts,
        vec!["list=(1 2 3)".to_string()]
    );
}

/// One rendering serves the formatter, the mandala and the record. A value
/// that printed differently in a trace than on the page would make the trace
/// useless for the one thing it is for.
#[test]
fn syntax_renders_the_way_the_page_reads() {
    let source = r#"(= p '(-> "one" "two") ($ "p=" p))"#;
    let prompts = run(source, &["ok"]).prompts;
    assert_eq!(prompts, vec![r#"p=(-> "one" "two")"#.to_string()]);
    // And what it rendered to is what parses back.
    assert!(parse(r#"(-> "one" "two")"#).is_ok());
}

// ── eval, with no operator ─────────────────────────────────────────────────

/// `eval` is a name bound to syntax, called. There is no `eval` operator and
/// there does not need to be one.
#[test]
fn a_name_bound_to_syntax_runs_when_it_is_called() {
    let run = run(r#"(= p '("hi") (p))"#, &["ANSWER"]);
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.prompts, vec!["hi".to_string()]);
    assert_eq!(run.output.as_deref(), Some("ANSWER"));
}

#[test]
fn an_evaluated_program_is_a_whole_program_not_one_prompt() {
    let run = run(r#"(= p '(-> "one" "two") (p))"#, &["FIRST", "SECOND"]);
    assert_eq!(run.prompts.len(), 2, "{:?}", run.prompts);
    assert_eq!(run.prompts[0], "one");
    assert!(run.prompts[1].starts_with("two"), "{:?}", run.prompts);
    assert_eq!(run.output.as_deref(), Some("SECOND"));
}

/// **The rule that keeps cost readable.**
///
/// Rebis's claim is that one written prompt is one firing, so a program's
/// price can be counted by reading it. An unrestricted `eval` would end that:
/// a program could assemble prompt text at runtime and run it.
///
/// The value kind settles it structurally rather than by prohibition. Text may
/// fill a hole in syntax; text may never BECOME structure. `Value::Syntax` has
/// exactly two written constructors, `'` and `<>`, plus one earned one, `><`,
/// which fires — so the prompts a run can produce stay bounded by what was
/// written plus what was paid for.
#[test]
fn text_never_becomes_structure() {
    // A name bound to TEXT and called is still an undefined macro, however
    // much that text looks like a program.
    let literal = run(r#"(= p "(\"hi\")" (p))"#, &["ok", "ok"]);
    assert!(
        literal.diagnostics.iter().any(|d| d.contains('p')),
        "text became runnable: {:?}",
        literal.diagnostics
    );
    assert!(
        !literal.prompts.iter().any(|p| p == "hi"),
        "a prompt was assembled at runtime and fired: {:?}",
        literal.prompts
    );
    // An answer from a MODEL is text, and stays text.
    let modelled = run(
        r#"(= answer ("What should I run?") (answer))"#,
        &[r#"("fire me")"#],
    );
    assert!(
        !modelled.prompts.iter().any(|p| p == "fire me"),
        "a model's answer was executed: {:?}",
        modelled.prompts
    );
}

/// Macros are looked up before bound names, so nothing written before this
/// existed can change meaning.
#[test]
fn a_macro_still_wins_over_a_name_bound_to_syntax() {
    let run = run(
        r#"((~ p () "FROM THE MACRO") (= p '("from the value") (p)))"#,
        &["ok", "ok"],
    );
    assert!(
        run.prompts.iter().any(|p| p == "FROM THE MACRO"),
        "{:?}",
        run.prompts
    );
}

#[test]
fn an_unknown_name_is_still_a_diagnostic() {
    let run = run("(nope)", &[]);
    assert!(
        run.diagnostics.iter().any(|d| d.contains("nope")),
        "{:?}",
        run.diagnostics
    );
}

// ── the program as data ────────────────────────────────────────────────────

/// `<>` runs — that is the sight half of the God Agent, and what makes a
/// self-driving loop work. `'<>` is the program as DATA. The two readings are
/// "run me" and "here I am", which is the distinction `'` already draws
/// everywhere else.
#[test]
fn a_program_can_take_itself_as_data_without_running_itself() {
    let source = r#"(= me '<> ($ "I am " me))"#;
    let outcome = run(source, &["ok"]);
    assert!(outcome.diagnostics.is_empty(), "{:?}", outcome.diagnostics);
    let asked = outcome.prompts.first().expect("one prompt");
    assert!(asked.starts_with("I am (= me '<>"), "{asked}");
    // It read the WHOLE program, which is what `<>` has always meant.
    assert!(asked.contains("I am "), "{asked}");
    // And exactly one firing: reading yourself is free.
    assert_eq!(outcome.prompts.len(), 1, "{:?}", outcome.prompts);
}

/// Everything above must survive the expansion machinery, since a list will
/// usually arrive through a macro.
#[test]
fn syntax_survives_macro_expansion() {
    let run = run(
        r#"((~ hold (thing) '(= kept ,thing ($ "kept=" kept))) (hold '(1 2 3)))"#,
        &["ok"],
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.prompts, vec!["kept=(1 2 3)".to_string()]);
}

#[test]
fn a_macro_can_be_handed_a_program_and_run_it() {
    let run = run(
        r#"((~ later (work) '(= p ,work (p))) (later '("do it")))"#,
        &["DONE"],
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.prompts, vec!["do it".to_string()]);
    assert_eq!(run.output.as_deref(), Some("DONE"));
}

/// `><` is the **earned** constructor: the one path from text to structure,
/// and it costs a firing. That is why the rule is "text may never become
/// structure" rather than "there is no such path" — the path exists, it is
/// visible on the page, and it is paid for.
#[test]
fn meta_is_the_one_path_from_text_to_structure_and_it_fires() {
    let outcome = run(r#"(>< "write a program")"#, &[r#"("generated")"#, "ANSWER"]);
    assert!(outcome.diagnostics.is_empty(), "{:?}", outcome.diagnostics);
    // Two calls: earning the program, then running what was earned.
    assert_eq!(outcome.prompts.len(), 2, "{:?}", outcome.prompts);
    assert_eq!(outcome.prompts[1], "generated");
}

/// And a quoted `><` is held rather than earned, by the same rule as `'<>`:
/// `'` says "this is syntax, not work", so the firing does not happen.
#[test]
fn a_quoted_meta_is_held_unfired() {
    let outcome = run(r#"(= m '(>< "write") ($ "held: " m))"#, &["ok"]);
    assert_eq!(outcome.prompts, vec![r#"held: (>< "write")"#.to_string()]);
}

/// Every other way a run obtains text — a model's answer, a recall, an
/// obtained input, an assembly — stays text when bound and called.
///
/// This is the adversarial form of `text_never_becomes_structure`: not one
/// example, but every producer of text the language has.
#[test]
fn no_producer_of_text_can_be_executed() {
    for source in [
        r#"(= a ("ask something") (a))"#,
        "(= a (? topic) (a))",
        r#"(= a ($ "(" "\"x\"" ")") (a))"#,
    ] {
        let outcome = run(source, &[r#"("SHOULD-NOT-RUN")"#, "ok"]);
        assert!(
            outcome.diagnostics.iter().any(|d| d.contains('a')),
            "{source} produced no refusal: {:?}",
            outcome.diagnostics
        );
        assert!(
            !outcome.prompts.iter().any(|p| p == "SHOULD-NOT-RUN"),
            "{source} executed assembled text: {:?}",
            outcome.prompts
        );
    }
}
