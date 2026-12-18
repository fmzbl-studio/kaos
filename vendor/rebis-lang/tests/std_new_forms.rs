//! The standard library's vocabulary for `</>`, `%?`, `?#` and `` ` ``:
//! std/rescue, std/items, std/capture, and the additions to std/control,
//! std/source and std/meta. Every test counts what fired.

mod support;

use rebis_lang::{orchestrate, parse, Orchestration};
use support::{empty_record, ScriptedOracle};

fn run(src: &str, answers: &[Option<&str>]) -> (Orchestration, Vec<String>) {
    let oracle = ScriptedOracle::answers(answers);
    let mut record = empty_record();
    let result = orchestrate(&parse(src).expect("parses"), &mut record, &oracle);
    (result, oracle.prompts())
}

fn clean(result: &Orchestration) {
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
}

// ── std/rescue ──────────────────────────────────────────────────────────

#[test]
fn std_first_of_tries_each_attempt_only_after_every_earlier_one_failed() {
    let (result, prompts) = run(
        r#"(# std/rescue)
           (std-first-of (% "one" "a" "b") (% "two" "a" "b") "three" "never")"#,
        &[Some("?"), Some("?"), Some("third"), Some("x")],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("third"));
    assert_eq!(prompts.len(), 3, "{prompts:#?}");
    assert!(prompts[1].contains("InvalidCondition") || prompts[1].contains('?'));
}

#[test]
fn std_quietly_handles_the_failure_and_std_failure_of_reports_it() {
    let (quiet, prompts) = run(
        r#"(# std/rescue) (std-quietly (% "gate" "y" "n"))"#,
        &[Some("unsure")],
    );
    clean(&quiet);
    assert_eq!(quiet.output, None);
    assert_eq!(prompts.len(), 1);

    let (reported, _) = run(
        r#"(# std/rescue) (std-failure-of (% "gate" "y" "n"))"#,
        &[Some("unsure")],
    );
    clean(&reported);
    assert!(reported.output.unwrap_or_default().contains("unsure"));
}

#[test]
fn std_retry_once_reruns_reading_why_the_first_failed() {
    let (result, prompts) = run(
        r#"(# std/rescue) (std-retry-once (% "Decide" "yes" "no"))"#,
        &[Some("hmm"), Some("1"), Some("done")],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("done"));
    assert!(
        prompts[1].contains("hmm"),
        "the retry read the failure: {prompts:#?}"
    );
}

#[test]
fn std_carried_reads_what_was_handed_in_or_seeds() {
    let (seeded, prompts) = run(r#"(# std/rescue) (std-carried "Seed")"#, &[Some("s")]);
    assert_eq!(seeded.output.as_deref(), Some("s"));
    assert_eq!(
        prompts,
        vec!["Seed".to_string()],
        "no runtime text on the seed"
    );
    let (carried, prompts) = run(
        r#"(# std/rescue) (-> "first" (std-carried "Seed"))"#,
        &[Some("handed")],
    );
    assert_eq!(carried.output.as_deref(), Some("handed"));
    assert_eq!(prompts.len(), 1);
}

// ── std/items ───────────────────────────────────────────────────────────

#[test]
fn std_map_items_fans_one_worker_out_per_item_the_model_listed() {
    let (result, prompts) = run(
        r#"(# std/items)
           (~ review (m) ($ "Review " m))
           (std-map-items "Merge" review "List modules")"#,
        &[
            Some("1. parser\n2. lexer\n3. printer"),
            Some("r1"),
            Some("r2"),
            Some("r3"),
            Some("merged"),
        ],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("merged"));
    assert_eq!(prompts.len(), 5, "{prompts:#?}");
    assert_eq!(prompts[1], "Review parser");
    assert_eq!(prompts[3], "Review printer");
    assert!(prompts[4].starts_with("Merge") && prompts[4].contains("r3"));
}

#[test]
fn std_each_item_gathers_for_free_and_std_item_count_counts_for_free() {
    let (result, prompts) = run(
        r#"(# std/items) (~ w (x) ($ "Do " x)) (std-each-item w "List")"#,
        &[Some("- a\n- b"), Some("did a"), Some("did b")],
    );
    clean(&result);
    assert_eq!(prompts.len(), 3);
    let out = result.output.unwrap_or_default();
    assert!(out.contains("did a") && out.contains("did b"), "{out}");

    let (count, prompts) = run(
        r#"(# std/items) (std-item-count "List")"#,
        &[Some("x\ny\nz\nw")],
    );
    assert_eq!(count.output.as_deref(), Some("4"));
    assert_eq!(prompts.len(), 1);
}

#[test]
fn std_best_item_costs_exactly_its_judge() {
    let (result, prompts) = run(
        r#"(# std/items) (std-best-item "Pick the safest" "List plans")"#,
        &[Some("1) risky\n2) safe"), Some("safe")],
    );
    clean(&result);
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("risky") && prompts[1].contains("safe"));
    assert_eq!(result.output.as_deref(), Some("safe"));
}

// ── std/capture ─────────────────────────────────────────────────────────

#[test]
fn std_curried_captures_its_first_argument_once() {
    let (result, prompts) = run(
        r#"(# std/capture)
           (~ compare (spec draft) ($ "Compare " draft " against " spec))
           (= check (std-curried compare "Read the spec")
              ([(.)] (check "draft A") (check "draft B")))"#,
        &[Some("THE SPEC"), Some("a"), Some("b")],
    );
    clean(&result);
    assert_eq!(prompts.len(), 3, "the spec was read once: {prompts:#?}");
    assert_eq!(prompts[1], "Compare draft A against THE SPEC");
    assert_eq!(prompts[2], "Compare draft B against THE SPEC");
}

#[test]
fn std_kept_is_a_free_thunk_and_std_briefed_worker_keeps_its_brief() {
    let (thunk, prompts) = run(
        r#"(# std/capture) (= t (std-kept "Read it") ($ "Using " (t) " and " (t)))"#,
        &[Some("the ticket"), Some("ok")],
    );
    clean(&thunk);
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[1], "Using the ticket and the ticket");

    let (briefed, prompts) = run(
        r#"(# std/capture)
           (~ audit (c) ($ "Audit " c))
           (= auditor (std-briefed-worker "Read the policy" audit) (auditor "change-1"))"#,
        &[Some("POLICY"), Some("audited")],
    );
    clean(&briefed);
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("POLICY") && prompts[1].contains("Audit change-1"));
}

#[test]
fn std_composed_captured_is_built_for_free() {
    let (result, prompts) = run(
        r#"(# std/capture)
           (~ tighten (x) (-> x "Tighten"))
           (~ verify (x) (-> x "Verify"))
           (= p (std-composed-captured tighten verify) (p "draft"))"#,
        &[Some("d"), Some("t"), Some("v")],
    );
    clean(&result);
    assert_eq!(prompts.len(), 3, "{prompts:#?}");
    assert_eq!(result.output.as_deref(), Some("v"));
}

// ── std/control, std/source, std/meta ──────────────────────────────────

#[test]
fn std_exit_if_stops_a_pipeline_at_the_first_accepted_stage() {
    let (result, prompts) = run(
        r#"(# std/control)
           (~ good (v) (-> v "Good? 0 or 1"))
           (-> "Draft" (std-exit-if good) "Tighten" (std-exit-if good) "Polish")
           "never""#,
        &[Some("d1"), Some("0"), Some("d2"), Some("1"), Some("x")],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("d2"));
    assert_eq!(
        prompts.len(),
        4,
        "polish and the trailing prompt never fired"
    );
}

#[test]
fn std_return_if_closes_only_when_its_condition_holds() {
    let (result, prompts) = run(
        r#"(# std/control)
           {(std-return-if "Known?" "Answer") "Derive"}"#,
        // std-binary asks the condition, then asks for the 0/1 verdict on it.
        &[Some("not yet"), Some("0"), Some("derived")],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("derived"));
    assert_eq!(prompts.len(), 3);
    let (result, prompts) = run(
        r#"(# std/control)
           {(std-return-if "Known?" "Answer") "Derive"}"#,
        &[Some("yes"), Some("1"), Some("the answer"), Some("x")],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("the answer"));
    assert_eq!(prompts.len(), 3, "Derive never fired");
}

#[test]
fn std_self_loop_carries_its_value_and_closes() {
    let (result, prompts) = run(
        r#"(# std/source)
           (~ step (v) (-> v "Improve"))
           (~ done (v) (-> v "Done? 0 or 1"))
           (std-self-loop "Draft" step done)"#,
        &[Some("v1"), Some("0"), Some("v2"), Some("1")],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("v2"));
    assert_eq!(prompts.len(), 4, "{prompts:#?}");
    assert!(prompts[3].contains("v2"));
}

#[test]
fn std_drafted_or_repairs_a_generator_that_wrote_nonsense() {
    let (result, prompts) = run(
        r#"(# std/meta) (std-drafted-or "Write a program" "Do it by hand")"#,
        &[Some("(((unbalanced"), Some("by hand")],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("by hand"));
    assert!(prompts[1].starts_with("Do it by hand"));
    assert!(
        prompts[1].contains("unbalanced"),
        "the fallback read the failure"
    );
}
