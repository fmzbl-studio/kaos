//! Macro hygiene — a macro's private names stay private.
//!
//! `~` substitutes a caller's expressions into a body, and that body may bind
//! names of its own with `=`. Before this, the two shared one namespace: a
//! macro binding `before` swallowed a caller's `before`, silently, with no
//! diagnostic and no way for the caller to know. Every macro's internal
//! bindings were part of its public contract — the opposite of what a library
//! is for.
//!
//! The fix is Scheme's rule and needs no operator: a name the BODY writes is
//! renamed per expansion; a name arriving as an ARGUMENT keeps the caller's
//! spelling. Two exemptions, both deliberate — `it`, which `->` binds
//! anaphorically on purpose, and parameter names, which are substitution sites.
//!
//! The renaming is invisible. Auditability is what this language sells, so a
//! record full of `before\u{1}7` would have cost more than the capture it
//! prevents.

mod support;

use rebis_lang::{format, orchestrate, parse, Record};
use support::{empty_record, ScriptedOracle};

/// Run and report what the model was actually asked. The prompts are the
/// evidence: capture shows up as a prompt built from the wrong binding.
fn asked(source: &str, answers: &[&str]) -> Vec<String> {
    let scripted: Vec<Option<&str>> = answers.iter().map(|a| Some(*a)).collect();
    let oracle = ScriptedOracle::answers(&scripted);
    let mut record: Record = empty_record();
    let _ = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    oracle.prompts()
}

/// The bug this exists for, in the shipped library.
///
/// `std-cheaper-than` binds `before` and `spent` in its own body and then
/// substitutes the caller's `accepted` expression inside that scope. A caller
/// who had bound `before` themselves got the macro's value instead — the run's
/// call count — and the prompt that went to the model was built from a number
/// the caller never mentioned.
#[test]
fn a_library_macro_no_longer_swallows_a_caller_s_binding() {
    let prompts = asked(
        r#"((# std/measure)
            (= before "NINETY-NINE"
               (std-cheaper-than 5 ("work") ($ "caller sees: " before) ("rejected"))))"#,
        &["w", "A", "B", "C"],
    );
    // `before` is the caller's: the answer to firing "NINETY-NINE", which is
    // "w". Before hygiene this read `caller sees: 1` — the macro's private
    // count of model calls, leaked into a prompt.
    assert!(
        prompts.iter().any(|p| p == "caller sees: w"),
        "the macro's `before` captured the caller's: {prompts:?}"
    );
    assert!(
        !prompts
            .iter()
            .any(|p| p.starts_with("caller sees: ") && p.ends_with('1')),
        "still capturing: {prompts:?}"
    );
}

/// The same thing at its smallest, so the mechanism is visible without a
/// library macro's other moving parts.
#[test]
fn a_macro_s_own_binding_cannot_reach_an_argument() {
    let prompts = asked(
        r#"((~ shadow (work) '(= n "MACRO" ,work))
            (= n "CALLER" (shadow ($ "n is " n))))"#,
        &["caller-value", "MACRO-value", "x"],
    );
    // The argument `($ "n is " n)` was written by the caller, so its `n` is the
    // caller's binding — whatever the macro happens to bind inside.
    assert!(
        prompts.iter().any(|p| p == "n is caller-value"),
        "{prompts:?}"
    );
}

/// Nesting is where an unhygienic expander does the most damage, and where a
/// half-correct one looks fine.
///
/// Two macros, each privately binding `n`, with the caller's own `n` referenced
/// in an argument that travels through both. The argument must still see the
/// CALLER's binding — not the outer macro's, and not the inner one's, which is
/// the value it would have picked up before renaming existed.
#[test]
fn a_caller_s_name_survives_two_macros_that_both_bind_it() {
    let prompts = asked(
        r#"((~ inner (w) '(= n "INNER" ,w))
            (~ outer (w) '(= n "OUTER" (inner ,w)))
            (= n "CALLER" (outer ($ "sees " n))))"#,
        &["caller-val", "outer-val", "inner-val", "z"],
    );
    assert!(
        prompts.iter().any(|p| p == "sees caller-val"),
        "an inner macro's private `n` reached the caller's argument: {prompts:?}"
    );
    // Each macro still got its own binding — hygiene renames, it does not drop.
    assert!(prompts.iter().any(|p| p == "OUTER"), "{prompts:?}");
    assert!(prompts.iter().any(|p| p == "INNER"), "{prompts:?}");
}

/// A binding inside an imaginary space, where the record is a clone and the
/// scope closes differently. Renaming has to survive that too.
#[test]
fn renaming_holds_inside_an_imaginary_space() {
    let prompts = asked(
        r#"((~ m (w) '(= k ,w {($ "in " k)})) (= k "OUTER" (m "x")))"#,
        &["outer-val", "inner-val", "z", "y"],
    );
    assert!(prompts.iter().any(|p| p == "in inner-val"), "{prompts:?}");
}

/// `it` is exempt, so a macro can deliberately hand a value to the expression
/// it was given.
///
/// This is the anaphoric macro, and it is the one case where capture is the
/// POINT: the caller writes an argument mentioning `it`, knowing the macro will
/// bind it. Renaming would break the only form whose contract is that a name
/// crosses the boundary.
///
/// (`->` binds `it` as a runtime port, and only in the numeric plane, so
/// `freshen` — which rewrites `=` — never sees it. The exemption bites only on
/// an explicit `(= it …)` written in a body.)
#[test]
fn the_anaphor_is_exempt_so_a_macro_may_offer_a_name() {
    let prompts = asked(
        r#"((~ give (use) '(= it "SEEN" ,use)) (give ($ "got " it)))"#,
        &["ONE", "TWO"],
    );
    assert!(
        prompts.iter().any(|p| p == "got ONE"),
        "`it` did not cross the boundary: {prompts:?}"
    );
}

/// Renaming must not reach the page. The formatter, the mandala and the record
/// share one rendering, and all three show what was written.
#[test]
fn a_renamed_binding_is_invisible() {
    let source = r#"((~ hold (work) '(= kept "x" ,work)) (hold "y"))"#;
    let printed = format(&parse(source).expect("parse"));
    assert!(
        !printed.contains('\u{1}'),
        "hygiene mark reached the page: {printed}"
    );
    assert_eq!(printed, source, "the program prints as written");

    // And after a run, nothing in the record carries a mark either.
    let oracle = ScriptedOracle::answers(&[Some("a"), Some("b")]);
    let mut record: Record = empty_record();
    let _ = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(!record.holds("\u{1}"), "a hygiene mark reached the record");
    for prompt in oracle.prompts() {
        assert!(!prompt.contains('\u{1}'), "mark in a prompt: {prompt}");
    }
}

/// The mark must not escape ANYWHERE, so this scans everything a run produces
/// rather than the places I happened to think of.
///
/// It caught three real leaks that the formatter test did not: `ValueBound`,
/// `UnboundValue` and `InputReceived` all carried the name straight from the
/// engine, so a trace read `& input seen\u{1}0` — which renders in a terminal
/// as `seen0`, a name nobody wrote and nobody could search for.
#[test]
fn the_mark_escapes_nowhere_a_person_can_read() {
    // Exercises binding, port reads, mediation and recall through a library
    // macro that binds a name of its own.
    let source = r#"((# std/correspondence)
        (~ risk (v) (-> v "R.")) (~ cost (v) (-> v "C.")) (~ gain (v) (-> v "G."))
        (std-share consensus risk cost gain "subject"))"#;
    let oracle = ScriptedOracle::answers(&[Some("a"), Some("b"), Some("c"), Some("d"), Some("e")]);
    let mut record: Record = empty_record();
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);

    for event in &run.events {
        let rendered = format!("{event:?}");
        assert!(!rendered.contains('\u{1}'), "mark in an event: {rendered}");
    }
    for diagnostic in &run.diagnostics {
        let rendered = format!("{diagnostic}");
        assert!(
            !rendered.contains('\u{1}'),
            "mark in a diagnostic: {rendered}"
        );
        assert!(
            !format!("{diagnostic:?}").contains('\u{1}'),
            "mark in a diagnostic"
        );
    }
    assert!(!record.holds("\u{1}"), "mark in the record");
    for prompt in oracle.prompts() {
        assert!(!prompt.contains('\u{1}'), "mark in a prompt: {prompt}");
    }
    if let Some(output) = &run.output {
        assert!(!output.contains('\u{1}'), "mark in the output: {output}");
    }
}

/// Two expansions of one macro must not share a name, or a recursive call
/// would overwrite its own parent's binding.
#[test]
fn each_expansion_gets_its_own_names() {
    // The bound value must be a form that PRODUCES something — a bare numeral
    // is not a text-plane expression, so `(= step 3 …)` leaves `step` unbound
    // whether or not anything was renamed.
    let prompts = asked(
        r#"((# std/measure)
            (~ down (n)
              '(% |([same] ,n 0)|
                  ("floor")
                  (= step |,n| (down |($ step (^ 1))|))))
            (down 3))"#,
        &["a", "b", "c", "d"],
    );
    // Four levels, one prompt at the bottom: if the expansions shared `step`,
    // the countdown could not descend and the budget would stop it first.
    assert_eq!(prompts, vec!["floor".to_string()], "{prompts:?}");
}

/// A parameter is a substitution site, not a binding, so it is never renamed.
/// This is what keeps the unquoted macro form working, where a bare symbol
/// matching a parameter IS the hole.
#[test]
fn a_parameter_name_is_never_renamed() {
    let prompts = asked(
        r#"((~ plain (value) ($ "got " value)) (plain "it"))"#,
        &["z"],
    );
    assert_eq!(prompts, vec!["got it".to_string()], "{prompts:?}");
}

/// A `=` inside a nested quote is a template being produced, not a binding
/// being executed. It belongs to whoever eventually runs it, so this expansion
/// must leave it exactly as written.
#[test]
fn a_binding_inside_a_produced_template_is_left_alone() {
    let source = r#"((~ make (x) ''(= inner ,x inner)) (make "v"))"#;
    let tree = parse(source).expect("parse");
    let printed = format(&tree);
    assert!(printed.contains("inner"), "{printed}");
    assert!(!printed.contains('\u{1}'), "{printed}");
}

/// Shadowing inside one body still works: an inner `=` of the same name wins
/// over the outer one, exactly as it did before renaming existed.
#[test]
fn shadowing_within_a_body_is_unchanged() {
    let prompts = asked(
        r#"((~ nest (tail) '(= v "outer" (= v "inner" ($ "v=" v " " ,tail))))
            (nest "end"))"#,
        &["OUT", "IN", "z"],
    );
    assert!(
        prompts.iter().any(|p| p == "v=IN end"),
        "the inner binding should win: {prompts:?}"
    );
}

/// Hygiene must not change what anything costs. The whole language is built on
/// one written prompt being one firing, and a renaming pass that duplicated an
/// expansion would break that silently.
#[test]
fn renaming_fires_nothing_and_changes_no_count() {
    let prompts = asked(
        r#"((~ twice (a) '(= held ,a ($ held " and " held))) (twice "once"))"#,
        &["ANSWER", "x"],
    );
    // `=` computes its value once however often the name appears — unchanged.
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert_eq!(prompts[0], "once");
    assert_eq!(prompts[1], "ANSWER and ANSWER");
}
