//! The four forms that close the language's control and data gaps:
//! `</>` close, `%?` rescue, `?#` items, and `` ` `` quasiquote.
//!
//! Each test states the property it pins in its name. Cost claims are made
//! against the oracle's own count of what fired, never against a reading of
//! the source.

mod support;

use rebis_lang::{
    format, invert_syntax, orchestrate, parse, pretty_format, solve, tokens, typecheck,
    ExecutionEvent, Expr, TokenKind,
};
use support::{empty_record, ScriptedOracle};

fn run(src: &str, answers: &[Option<&str>]) -> (rebis_lang::Orchestration, ScriptedOracle) {
    let oracle = ScriptedOracle::answers(answers);
    let mut record = empty_record();
    let run = orchestrate(&parse(src).expect("parses"), &mut record, &oracle);
    (run, oracle)
}

// ── syntax ──────────────────────────────────────────────────────────────

#[test]
fn every_new_form_round_trips_through_the_formatter() {
    for src in [
        r#"(</> "done")"#,
        "(</>)",
        r#"(</> "a" "b")"#,
        r#"(%? "try" "repair")"#,
        "(?# found)",
        r#"(?# "a" found)"#,
        "`(~ (x) ($ ,k x))",
        "`()",
        r#"`("a" ,b)"#,
    ] {
        let parsed = parse(src).expect(src);
        let printed = format(&parsed);
        assert_eq!(printed, src, "canonical form");
        assert_eq!(parse(&printed).expect("reparse"), parsed, "{src}");
        assert_eq!(
            parse(&pretty_format(&parsed)).expect("pretty"),
            parsed,
            "{src}"
        );
    }
}

#[test]
fn the_new_glyphs_are_tokens_and_end_words() {
    let kinds = |src: &str| -> Vec<TokenKind> {
        tokens(src)
            .into_iter()
            .map(|token| token.kind)
            .filter(|kind| *kind != TokenKind::Whitespace)
            .collect()
    };
    assert!(kinds("(</> x)").contains(&TokenKind::Close));
    assert!(kinds("(%? a b)").contains(&TokenKind::Rescue));
    assert!(kinds("(?# a)").contains(&TokenKind::Items));
    assert!(kinds("`x").contains(&TokenKind::Quasi));
    // `<>` still lexes as source, and `<-` as the arrow.
    assert!(kinds("<>").contains(&TokenKind::Source));
    assert!(kinds("(<- a b)").contains(&TokenKind::Backflow));
    // A backtick ends a word, like every other structural mark.
    assert_eq!(
        parse("(f a`b)").unwrap(),
        parse("(f a `b)").unwrap(),
        "`a`b` is a word and a quasiquote"
    );
}

#[test]
fn a_rescue_needs_exactly_two_operands_and_items_one_or_more() {
    assert!(parse(r#"(%? "a")"#).is_err());
    assert!(parse(r#"(%? "a" "b" "c")"#).is_err());
    assert!(parse("(?#)").is_err());
}

#[test]
fn the_dual_passes_through_every_new_form() {
    for src in [
        r#"(</> (-> "a" "b"))"#,
        r#"(%? (-> "a" "b") (<- "c" "d"))"#,
        "(?# x)",
        r#"`(-> "a" ,b)"#,
    ] {
        let parsed = parse(src).unwrap();
        assert_eq!(invert_syntax(&invert_syntax(&parsed)), parsed, "{src}");
    }
}

// ── </> close ───────────────────────────────────────────────────────────

#[test]
fn a_close_ends_the_run_with_its_answer_and_nothing_after_it_fires() {
    let (run, oracle) = run(
        r#""first" (</> "second") "never""#,
        &[Some("one"), Some("two"), Some("three")],
    );
    assert_eq!(run.output.as_deref(), Some("two"));
    assert_eq!(
        oracle.prompts().len(),
        2,
        "the prompt after the close never fired"
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert!(run
        .events
        .iter()
        .any(|event| matches!(event, ExecutionEvent::Closed { answer: Some(a) } if a == "two")));
}

#[test]
fn a_close_inside_a_gate_stops_a_loop_as_soon_as_the_answer_is_known() {
    // The shape `</>` exists for: a loop that re-enters itself with `<>`
    // until a gate says the answer is good, then leaves with it.
    let (run, oracle) = run(
        r#"(= draft "Draft" (% (-> draft "Good? 1 or 0") (</> draft) <>))"#,
        &[
            Some("rough"),
            Some("0"),
            Some("better"),
            Some("0"),
            Some("final"),
            Some("1"),
        ],
    );
    assert_eq!(run.output.as_deref(), Some("final"));
    assert_eq!(oracle.prompts().len(), 6);
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
}

#[test]
fn a_space_catches_a_close_and_its_continuation_runs() {
    let (run, oracle) = run(
        r#"(-> {"inside" (</> "found") "skipped"} "after")"#,
        &[Some("x"), Some("the finding"), Some("reported")],
    );
    assert_eq!(run.output.as_deref(), Some("reported"));
    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 3);
    assert!(
        prompts[2].contains("the finding"),
        "the space answered what it closed with"
    );
}

#[test]
fn a_bare_close_stops_with_nothing() {
    let (run, oracle) = run(r#""a" (</>) "b""#, &[Some("x"), Some("y")]);
    assert_eq!(run.output, None);
    assert_eq!(oracle.prompts().len(), 1);
}

#[test]
fn a_close_inside_a_macro_closes_the_callers_boundary() {
    // Dynamic extent: a macro is expanded in place, so its close is the
    // caller's close — which is what lets a library write an early exit.
    let (run, oracle) = run(
        r#"(~ finish (x) (</> x)) "a" (finish "b") "c""#,
        &[Some("1"), Some("2"), Some("3")],
    );
    assert_eq!(run.output.as_deref(), Some("2"));
    assert_eq!(oracle.prompts().len(), 2);
}

#[test]
fn the_cost_floor_does_not_charge_what_a_close_makes_unreachable() {
    let floor = |src: &str| solve(&parse(src).unwrap()).program_cost.fires;
    assert_eq!(floor(r#""a" (</> "b") "c" "d""#), 2);
    // Inside a space the close is caught, so what follows the space is paid.
    assert_eq!(floor(r#"{"a" (</> "b") "c"} "d""#), 3);
    // Through a macro, too.
    assert_eq!(floor(r#"(~ stop (x) (</> x)) (stop "a") "b""#), 1);
}

// ── %? rescue ───────────────────────────────────────────────────────────

#[test]
fn a_rescue_that_answered_never_runs_its_repair() {
    let (run, oracle) = run(r#"(%? "try" "repair")"#, &[Some("worked"), Some("unused")]);
    assert_eq!(run.output.as_deref(), Some("worked"));
    assert_eq!(oracle.prompts().len(), 1);
}

#[test]
fn a_rescue_hands_the_failure_to_its_repair_and_counts_it_handled() {
    // An invalid gate is a diagnostic and answers nothing — a real failure.
    let (run, oracle) = run(
        r#"(%? (% "decide" "yes" "no") "Repair what failed")"#,
        &[Some("maybe"), Some("repaired")],
    );
    assert_eq!(run.output.as_deref(), Some("repaired"));
    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(
        prompts[1].contains("maybe"),
        "the repair read the diagnostic as its INPUT: {}",
        prompts[1]
    );
    assert!(run.diagnostics.is_empty(), "handled: {:?}", run.diagnostics);
    assert!(run.events.iter().any(
        |event| matches!(event, ExecutionEvent::Rescued { diagnostics } if diagnostics.len() == 1)
    ));
}

#[test]
fn a_rescue_with_the_identity_answers_the_failure_itself() {
    let (run, oracle) = run(r#"(%? (% "decide" "y" "n") (.))"#, &[Some("perhaps")]);
    assert_eq!(oracle.prompts().len(), 1);
    assert!(run.output.unwrap_or_default().contains("perhaps"));
}

#[test]
fn a_close_passes_through_a_rescue_untouched() {
    let (run, oracle) = run(
        r#"(%? (</> "done") "repair") "after""#,
        &[Some("closed"), Some("x"), Some("y")],
    );
    assert_eq!(run.output.as_deref(), Some("closed"));
    assert_eq!(oracle.prompts().len(), 1);
}

#[test]
fn a_rescue_is_priced_at_its_attempt_and_typed_as_a_coproduct() {
    let floor = |src: &str| solve(&parse(src).unwrap()).program_cost.fires;
    assert_eq!(floor(r#"(%? (-> "a" "b") "repair")"#), 2);
    let mismatch = typecheck(
        &parse(
            r#"(_ good (? A) Text) (_ bad (? A) Number)
               (~ good (x) "g") (~ bad (x) "b")
               (%? (good 1) (bad 1))"#,
        )
        .unwrap(),
    );
    assert!(
        mismatch.iter().any(|d| d.message.contains("`%?`")),
        "{mismatch:?}"
    );
}

// ── ?# items ────────────────────────────────────────────────────────────

#[test]
fn items_reads_numbered_lines_and_drops_the_preamble_for_free() {
    let (run, oracle) = run(
        r#"(= found "List causes" |([count] (?# found))|)"#,
        &[Some(
            "Here are the causes:\n1. the queue\n2. the timer\n   which drifts\n3. the lock",
        )],
    );
    assert_eq!(oracle.prompts().len(), 1, "reading items fires nothing");
    assert_eq!(run.output.as_deref(), Some("3"));
}

#[test]
fn items_are_held_text_that_spread_and_never_fire() {
    // Spread into a square: one branch per item, each an inert item that
    // answers its own text, so only the mediator fires.
    let (run, oracle) = run(
        r#"(= found "List" (= xs (?# found) (["Pick one"] ,xs)))"#,
        &[Some("- red\n- green\n- blue"), Some("green")],
    );
    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(prompts[1].contains("red") && prompts[1].contains("blue"));
    assert_eq!(run.output.as_deref(), Some("green"));
}

#[test]
fn items_spread_where_they_are_written_when_they_read_a_name() {
    let (run, oracle) = run(
        r#"(~ each (,xs) |([count] ,xs)|) (= found "List" (each ,(?# found)))"#,
        &[Some("a\nb\n\nc")],
    );
    assert_eq!(oracle.prompts().len(), 1);
    assert_eq!(run.output.as_deref(), Some("3"));
}

#[test]
fn items_interpolate_renumbered() {
    let (_, oracle) = run(
        r#"(= found "List" ($ "Rank these: " (?# found)))"#,
        &[Some("* a\n* b"), Some("ok")],
    );
    assert!(oracle.prompts()[1].contains("1. a\n2. b"));
}

#[test]
fn held_text_answers_and_interpolates_its_characters() {
    let (run, oracle) = run(r#"(-> '"plain words" "Use: ")"#, &[Some("used")]);
    assert_eq!(oracle.prompts().len(), 1, "held text did not fire");
    assert!(oracle.prompts()[0].contains("plain words"));
    assert!(
        !oracle.prompts()[0].contains("\"plain words\""),
        "no quotes leak in"
    );
    assert_eq!(run.output.as_deref(), Some("used"));
}

// ── ` quasiquote ───────────────────────────────────────────────────────

#[test]
fn a_backtick_captures_what_its_names_stand_for_where_it_runs() {
    let (run, oracle) = run(
        r#"(= k "Name the subsystem"
             (= probe `(~ (x) ($ "Investigate " ,k " for " x))
                (probe "timeouts")))"#,
        &[Some("the retry queue"), Some("found it")],
    );
    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(
        prompts[1].contains("Investigate the retry queue for timeouts"),
        "{}",
        prompts[1]
    );
    assert_eq!(run.output.as_deref(), Some("found it"));
}

#[test]
fn a_plain_quote_still_fills_nothing() {
    let (run, _) = run(r#"(= k "v" '(a ,k))"#, &[Some("value")]);
    let value = run.value.expect("syntax");
    assert!(format!("{value}").contains(",k"), "{value}");
}

#[test]
fn a_backtick_fills_syntax_as_itself_and_leaves_unbound_holes() {
    let (run, oracle) = run(r#"(= step '(-> "a" "b") `(,step ,missing))"#, &[]);
    assert_eq!(oracle.prompts().len(), 0);
    let Some(rebis_lang::Value::Syntax(expr)) = run.value else {
        panic!("a backtick answers syntax");
    };
    let printed = format(&expr);
    assert!(printed.contains(r#"(-> "a" "b")"#), "{printed}");
    assert!(printed.contains(",missing"), "{printed}");
}

#[test]
fn a_macro_parameter_fills_a_backtick_at_expansion() {
    let (run, oracle) = run(
        r#"(~ asker (topic) `(~ (x) ($ ,topic ": " x)))
           (= ask (asker "Summarize") (ask "the incident"))"#,
        &[Some("summary")],
    );
    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    assert!(
        prompts[0].contains("Summarize: the incident"),
        "{}",
        prompts[0]
    );
    assert_eq!(run.output.as_deref(), Some("summary"));
}

#[test]
fn a_backtick_is_free() {
    assert_eq!(
        solve(&parse(r#"`(-> "a" "b")"#).unwrap())
            .program_cost
            .fires,
        0
    );
    assert!(matches!(parse("`x").unwrap(), Expr::Quasi(_)));
}

#[test]
fn a_program_carries_its_state_through_its_own_re_entry() {
    // The loop idiom the four forms make possible without a recursive macro:
    // `(.)` reads what the re-entry handed in, `%?` supplies the first draft
    // when nothing was, and `</>` leaves the moment the gate says done.
    let (run, oracle) = run(
        r#"(= current (%? (.) "Write the first draft")
             (% (-> current "Finished? 1 or 0")
                (</> current)
                (-> current "Improve it once" <>)))"#,
        &[Some("draft one"), Some("0"), Some("draft two"), Some("1")],
    );
    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 4, "{prompts:#?}");
    assert!(prompts[3].contains("draft two"), "{prompts:#?}");
    assert_eq!(run.output.as_deref(), Some("draft two"));
}

// ── the laws docs/ALGEBRA.md states ────────────────────────────────────

fn answer(src: &str, answers: &[Option<&str>]) -> (Option<String>, Vec<String>) {
    let (run, oracle) = run(src, answers);
    (run.output, oracle.prompts())
}

#[test]
fn law_a_close_is_a_right_zero_within_its_boundary() {
    let script = [Some("a"), Some("b"), Some("c"), Some("d")];
    assert_eq!(
        answer(r#""A" (</> "B") "C""#, &script),
        answer(r#""A" (</> "B")"#, &script)
    );
    let (spaced, _) = answer(r#"(-> {(</> "B") "C"} "D")"#, &script);
    let (plain, _) = answer(r#"(-> "B" "D")"#, &script);
    assert_eq!(spaced, plain);
}

#[test]
fn law_a_space_catches_exactly_one_level() {
    let script = [Some("inner"), Some("outer")];
    assert_eq!(
        answer(r#"{(</> "B")}"#, &script).0.as_deref(),
        Some("inner")
    );
    // An outer space's continuation runs; the inner one's does not.
    let (out, prompts) = answer(r#"{{(</> "B") "skipped"} "after"}"#, &script);
    assert_eq!(out.as_deref(), Some("outer"));
    assert_eq!(prompts.len(), 2);
}

#[test]
fn law_rescue_is_left_biased_and_associative() {
    let failing = r#"(% "gate" "y" "n")"#;
    for script in [
        vec![Some("x"), Some("fallback")],
        vec![Some("x"), Some("y-ish"), Some("z")],
    ] {
        let left = answer(&format!(r#"(%? {failing} (%? {failing} "C"))"#), &script);
        let right = answer(&format!(r#"(%? (%? {failing} {failing}) "C")"#), &script);
        assert_eq!(left.0, right.0);
        assert_eq!(left.1.len(), right.1.len());
    }
    assert_eq!(
        answer(r#"(%? "A" "B")"#, &[Some("a")]).0.as_deref(),
        Some("a")
    );
}

#[test]
fn law_items_are_idempotent_on_their_rendering() {
    // `$` over nothing but lists appends them, so the text reading needs one
    // text operand beside the items.
    let program = r#"(= t "List" ($ "" (?# t)))"#;
    let (_, prompts) = answer(program, &[Some("Intro:\n- one\n- two\n  more"), Some("x")]);
    let rendered = prompts[1].clone();
    assert_eq!(rendered, "1. one\n2. two more");
    let (_, again) = answer(program, &[Some(rendered.as_str()), Some("x")]);
    assert_eq!(again[1], rendered);
}

#[test]
fn law_a_backtick_with_no_bound_holes_is_a_quote() {
    for src in [r#"(-> "a" "b")"#, "(a ,b)", "()"] {
        let (quasi, _) = answer(&format!("`{src}"), &[]);
        let (quote, _) = answer(&format!("'{src}"), &[]);
        assert_eq!(quasi, quote, "{src}");
        let parsed = parse(&format!("`{src}")).unwrap();
        assert_eq!(invert_syntax(&invert_syntax(&parsed)), parsed);
    }
}

#[test]
fn a_close_in_a_square_branch_ends_the_square_before_its_mediator() {
    let (out, prompts) = answer(
        r#"(["mediate"] "a" (</> "b") "c") "after""#,
        &[Some("1"), Some("2"), Some("3"), Some("4")],
    );
    assert_eq!(out.as_deref(), Some("2"));
    assert!(
        !prompts.iter().any(|p| p.starts_with("mediate")),
        "{prompts:?}"
    );
    assert!(
        !prompts.iter().any(|p| p.starts_with("after")),
        "{prompts:?}"
    );
}

#[test]
fn a_backtick_follows_the_macros_hygiene_renames() {
    // `k` is bound inside the macro body and renamed for hygiene; the hole
    // must follow it, not reach a caller's `k`.
    let (out, prompts) = answer(
        r#"(~ make (q) (= k q `(~ (x) ($ ,k " / " x))))
           (= k "caller's k"
              (= f (make "Built for") (f "item")))"#,
        &[Some("caller answer"), Some("built answer"), Some("done")],
    );
    let last = prompts.last().cloned().unwrap_or_default();
    assert!(last.contains("built answer / item"), "{prompts:#?}");
    assert_eq!(out.as_deref(), Some("done"));
}

#[test]
fn a_silent_decline_hands_the_repair_the_attempts_own_input() {
    // No diagnostic, so no runtime text: the seed prompt is exactly as written.
    let (_, prompts) = answer(r#"(%? (.) "Seed")"#, &[Some("s")]);
    assert_eq!(prompts, vec!["Seed".to_string()]);
    let (out, prompts) = answer(r#"(-> "first" (%? (.) "Seed"))"#, &[Some("carried")]);
    assert_eq!(out.as_deref(), Some("carried"));
    assert_eq!(
        prompts.len(),
        1,
        "the identity answered; the seed never ran"
    );
}

#[test]
fn every_attempt_is_bracketed_by_a_start_and_exactly_one_end() {
    for (src, answers, rescued) in [
        (r#"(%? "a" "b")"#, vec![Some("x")], false),
        (
            r#"(%? (% "g" "y" "n") "b")"#,
            vec![Some("?"), Some("r")],
            true,
        ),
        (
            r#"(%? (%? (% "g" "y" "n") "inner") "outer")"#,
            vec![Some("?"), Some("r")],
            false,
        ),
    ] {
        let (result, _) = run(src, &answers);
        let marks: Vec<&str> = result
            .events
            .iter()
            .filter_map(|event| match event {
                ExecutionEvent::AttemptStarted => Some("("),
                ExecutionEvent::AttemptKept => Some(")"),
                ExecutionEvent::Rescued { .. } => Some("!"),
                _ => None,
            })
            .collect();
        let opens = marks.iter().filter(|m| **m == "(").count();
        let ends = marks.len() - opens;
        assert_eq!(opens, ends, "{src}: {marks:?}");
        assert_eq!(marks.last() == Some(&"!"), rescued, "{src}: {marks:?}");
    }
}
