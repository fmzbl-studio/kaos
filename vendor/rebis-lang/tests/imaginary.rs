//! `{ … }` — the imaginary space, and what does and does not survive it.
//!
//! Every assertion here is about MEMORY, never about work. A space changes
//! what the run remembers, not what it does: the same program with and without
//! braces fires the same prompts in the same order and traces all of them. So
//! each test runs one program twice, once bare and once enclosed, and asks the
//! record what it holds afterwards.

mod support;

use rebis_lang::{format, invert_syntax, orchestrate, parse};
use support::{empty_record, ScriptedOracle};

/// Whether the record can reach anything under this topic.
fn remembers(record: &rebis_lang::Record, topic: &str) -> bool {
    !record.recall(topic, 8, 1597).is_empty()
}

#[test]
fn a_space_keeps_its_answer_and_forgets_its_working() {
    // Two prompts inside one boundary. The second is the boundary's answer.
    let oracle = ScriptedOracle::answers(&[Some("phlogiston"), Some("oxygen")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"{"first" "second"}"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert_eq!(run.output.as_deref(), Some("oxygen"), "the space answers");
    assert_eq!(run.firings.len(), 2, "both prompts fired — a space is free");
    assert!(
        remembers(&record, "oxygen"),
        "the answer crossed out and is evidence"
    );
    assert!(
        !remembers(&record, "phlogiston"),
        "the working did not cross out and is not evidence"
    );
}

#[test]
fn the_same_program_bare_remembers_everything() {
    // The control. Identical source but for the delimiter, identical firings,
    // and the difference is entirely in the record.
    let oracle = ScriptedOracle::answers(&[Some("phlogiston"), Some("oxygen")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"("first" "second")"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert_eq!(run.firings.len(), 2);
    assert!(remembers(&record, "oxygen"));
    assert!(
        remembers(&record, "phlogiston"),
        "outside a space, working IS evidence — this is what a space removes"
    );
}

#[test]
fn a_space_recalls_its_own_earlier_stages() {
    // Isolation is from the outside, not from itself: a space that could not
    // remember its own first stage could hold no multi-step work at all.
    let oracle = ScriptedOracle::answers(&[Some("the retry queue drops on restart"), None]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"{"observe" (? "retry queue")}"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert_eq!(
        run.output.as_deref(),
        Some("the retry queue drops on restart"),
        "the flashback inside the space reached the space's own first answer"
    );
}

#[test]
fn a_dream_inside_a_space_is_not_kept() {
    // You do not get to keep a promise you made in a dream.
    let oracle = ScriptedOracle::answers(&[Some("remember me")]);
    let mut record = empty_record();
    let run = orchestrate(&parse(r#"{(! "mark it")}"#).unwrap(), &mut record, &oracle);

    assert!(
        run.kept.is_empty(),
        "a mark to outlive the run, made inside something that did not happen"
    );
    assert_eq!(
        run.output.as_deref(),
        Some("remember me"),
        "the dream is still transparent to its body's answer"
    );
}

#[test]
fn a_dream_outside_a_space_is_still_kept() {
    let oracle = ScriptedOracle::answers(&[Some("remember me")]);
    let mut record = empty_record();
    let run = orchestrate(&parse(r#"(! "mark it")"#).unwrap(), &mut record, &oracle);
    assert_eq!(run.kept, vec!["remember me".to_string()]);
}

#[test]
fn nesting_makes_the_modality_relative() {
    // An inner space's answer is real to its enclosing space and unreal to the
    // run. Only the outermost crossing reaches the record.
    // Disjoint vocabulary on purpose: recall is token overlap, so two answers
    // sharing a word would reach each other and prove nothing.
    let oracle = ScriptedOracle::answers(&[Some("phlogiston"), Some("oxygen")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"{{"speculate"} "conclude"}"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert_eq!(run.output.as_deref(), Some("oxygen"));
    assert_eq!(record.len(), 1, "exactly one crossing reached the run");
    assert!(remembers(&record, "oxygen"));
    assert!(
        !remembers(&record, "phlogiston"),
        "the inner answer crossed into the outer snapshot, not into the run"
    );
}

#[test]
fn an_answer_of_nothing_crosses_nothing() {
    let oracle = ScriptedOracle::answers(&[Some("nothing")]);
    let mut record = empty_record();
    let _ = orchestrate(&parse(r#"{"ask"}"#).unwrap(), &mut record, &oracle);
    assert!(
        record.is_empty(),
        "a declined answer is not evidence, inside a space as anywhere else"
    );
}

#[test]
fn a_space_round_trips_through_canonical_source() {
    let source = r#"{(-> "one" "two")}"#;
    assert_eq!(format(&parse(source).unwrap()), source);
}

#[test]
fn the_dual_recurses_through_a_space_without_touching_it() {
    // Modality is not orientation. A route drawn inside a space still inverts
    // into its retrograde, and the boundary is unmoved.
    let forward = parse(r#"{(-> "one" "two")}"#).unwrap();
    let inverted = invert_syntax(&forward);
    assert_eq!(format(&inverted), r#"{(<- "one" "two")}"#);
    assert_eq!(
        format(&invert_syntax(&inverted)),
        r#"{(-> "one" "two")}"#,
        "still an involution"
    );
}

#[test]
fn an_empty_space_is_a_syntax_error() {
    assert!(parse("{}").is_err(), "a space needs something to imagine");
}

#[test]
fn an_unbalanced_space_names_its_own_delimiter() {
    let error = parse(r#"{"one""#).unwrap_err();
    assert!(
        error.message.contains('{'),
        "unbalanced `{{` should say so, not blame a paren: {}",
        error.message
    );
}

// ── the plane's own memory ──────────────────────────────────────────────────
//
// A dream inside a space keeps its answer for the PLANE: not for the run,
// which the space did not happen in, but for the spaces that come after it.
// Without this a space is amnesiac, and three explorations of one subject
// explore the same dead ends three times — the record that would have told the
// second one is exactly the record a space throws away.

#[test]
fn a_later_space_recalls_what_an_earlier_one_marked() {
    // Space one marks a finding. Space two recalls it — and could not have,
    // through the record, because space one's working record was discarded.
    let oracle = ScriptedOracle::answers(&[
        Some("The Grignard route fails on the ketone."),
        None,
        Some("read it"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(
            r#"({(! "What happened to the first route?")}
                {(-> (? Grignard) "Say what is already known.")})"#,
        )
        .unwrap(),
        &mut record,
        &oracle,
    );

    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 2, "the recall is free: {prompts:?}");
    assert!(
        prompts[1].contains("Grignard"),
        "the second space did not reach the first space's mark: {prompts:?}"
    );
    assert!(run.kept.is_empty(), "a plane mark must not reach the run");
}

#[test]
fn the_plane_never_becomes_evidence() {
    // The whole point: readable inside a space, invisible outside one.
    // The mark must not be the crossing, or the test proves nothing: a space's
    // own answer is always evidence, however it was produced.
    let oracle = ScriptedOracle::answers(&[Some("phlogiston is the cause"), Some("oxygen")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"{(! "the discarded reading") "the conclusion"}"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(run.output.as_deref(), Some("oxygen"), "the crossing");
    assert!(
        !remembers(&record, "phlogiston"),
        "a plane mark leaked into the record"
    );
    assert!(run.kept.is_empty(), "a plane mark leaked into the run");
    assert_eq!(record.len(), 1, "only the crossing is evidence");
}

#[test]
fn a_space_cannot_read_back_its_own_mark_and_double_it() {
    // Marks commit when the space closes, not when they are made. Made
    // readable immediately, a mark would be injected into the very record that
    // already holds it as an ordinary answer, and the space would see it twice.
    let oracle = ScriptedOracle::answers(&[Some("the beacon is green"), None]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"{(! "state it") (? beacon)}"#).unwrap(),
        &mut record,
        &oracle,
    );
    // One firing, one line. If the mark had been injected as well, the space's
    // record would hold the same sentence twice.
    assert_eq!(record.len(), 1);
}

#[test]
fn the_real_plane_still_keeps_for_the_run() {
    // The other half of the rule, so the two planes are visibly different.
    let oracle = ScriptedOracle::answers(&[Some("remember me")]);
    let mut record = empty_record();
    let run = orchestrate(&parse(r#"(! "mark it")"#).unwrap(), &mut record, &oracle);
    assert_eq!(run.kept, vec!["remember me".to_string()]);
}

#[test]
fn the_plane_is_unreadable_from_the_real_one() {
    // The isolation that makes the plane safe. The mark is deliberately NOT
    // the space's crossing, so the only way out would be the plane itself.
    let oracle = ScriptedOracle::answers(&[
        Some("The Grignard route fails."),
        Some("a conclusion"),
        Some("used"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"({(! "mark it") "conclude"} (-> (? Grignard) "use it"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    let reached = oracle
        .prompts()
        .iter()
        .any(|prompt| prompt.contains("Grignard"));
    assert!(
        !reached,
        "a plane mark was readable from the real plane: {:?}",
        oracle.prompts()
    );
    assert!(!remembers(&record, "Grignard"), "and it is not evidence");
    assert!(run.kept.is_empty());
}

#[test]
fn a_parent_space_sees_what_its_own_child_marked() {
    // The rule is uniform: a mark is readable by everything imaginary that
    // runs after the space that made it closed — including the space it
    // closed inside, which read the plane before that child existed.
    let oracle = ScriptedOracle::answers(&[
        Some("The Grignard route fails."),
        Some("a conclusion"),
        Some("used"),
    ]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"{{(! "mark it") "conclude"} (-> (? Grignard) "use it")}"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(
        oracle
            .prompts()
            .iter()
            .any(|prompt| prompt.contains("Grignard")),
        "the parent could not see its own child's mark: {:?}",
        oracle.prompts()
    );
}

#[test]
fn a_later_sibling_space_sees_it_at_any_depth() {
    let oracle = ScriptedOracle::answers(&[
        Some("The Grignard route fails."),
        Some("a conclusion"),
        Some("used"),
    ]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"{{(! "mark it") "conclude"} {(-> (? Grignard) "use it")}}"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(oracle
        .prompts()
        .iter()
        .any(|prompt| prompt.contains("Grignard")));
}

#[test]
fn a_space_counts_toward_the_syntax_depth_limit() {
    // The parser recurses through a boundary, so a delimiter the depth guard
    // does not count is a stack it can be driven off. Braces were added to the
    // lexer and the parser before they were added to the guard, and nesting
    // past the limit parsed cleanly — this is what says it does not any more.
    let deep = format!(
        "{}\"x\"{}",
        "{".repeat(rebis_lang::MAX_SYNTAX_DEPTH + 2),
        "}".repeat(rebis_lang::MAX_SYNTAX_DEPTH + 2)
    );
    let error = parse(&deep).expect_err("nesting past the limit must be refused");
    assert!(error.message.contains("depth"), "{}", error.message);

    // And mixed nesting counts as one depth, not two independent ones.
    let mixed = format!("{}\"x\"{}", "{(".repeat(200), ")}".repeat(200));
    assert!(parse(&mixed).is_err(), "braces and parens share one depth");
}

#[test]
fn a_higher_order_call_normalizes_inside_a_space() {
    // `(,op ,x)` is a Compose until it is normalized into a Call, and
    // normalization has to reach into every boundary that holds sub-programs.
    // It did not reach `{ }`, `| |`, `(>< …)`, `(* …)` or `(@ …)` — five forms
    // added after it was written — so a higher-order call inside any of them
    // silently stayed a group, and the failure surfaced somewhere else as a
    // symbol bound to nothing.
    let oracle = ScriptedOracle::answers(&[Some("said it"), Some("worked")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(
            r#"((~ call-it (op x) '{(,op ,x)})
                (~ shout (s) '(-> ,s "louder"))
                (call-it shout "hello"))"#,
        )
        .unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(run.output.as_deref(), Some("worked"));
}
