//! The runtime authors no prompt text.
//!
//! `SPEC.md` states it flatly: *"a model only ever receives quoted program
//! prompts, plus the documented `INPUT:` / `RESULT n:` transport labels that
//! carry routed answers."* That is a promise about who is speaking — every word
//! a model reads was written by the program, never by the language.
//!
//! It is also the kind of promise that gets broken one operator at a time, for
//! a good local reason each time. `@` broke it the week it was added, inventing
//! `BEFORE:` and `AFTER:` to hand a check the two sides of an edge — reasonable,
//! undocumented, and enough to make the clause false. It was reusing the labels
//! a square already uses; nothing had to be invented.
//!
//! So this checks the whole surface rather than trusting it: run a program that
//! exercises every form that fires, and prove that each prompt is a string the
//! PROGRAM wrote, plus transport and nothing else.

mod support;

use rebis_lang::{orchestrate, parse};
use support::{empty_record, ScriptedOracle};

/// The only labels the runtime is permitted to add.
const TRANSPORT: [&str; 2] = ["INPUT:", "RESULT "];

/// Split a fired prompt into what the program wrote and what was routed to it.
fn split(prompt: &str) -> (&str, Option<&str>) {
    match prompt.split_once("\n\nINPUT:\n") {
        Some((written, routed)) => (written, Some(routed)),
        None => (prompt, None),
    }
}

#[test]
fn every_prompt_is_program_text_plus_transport_and_nothing_else() {
    // Every form that can fire: a bare prompt, an arrow (adds INPUT), a square
    // (adds RESULT labels), a `$` composition, an invariant check (receives an
    // edge), the two thought wrappers, an effort, and a numeric plane beside
    // them (which must fire nothing at all).
    let source = r#"(
      (@ "RULE-CHECK"
         (-> "STAGE-ONE" "STAGE-TWO"))
      (["MEDIATE"] "BRANCH-A" "BRANCH-B")
      ($ "COMPOSED-" "TAIL")
      (<-> "THOUGHT-KEPT")
      (>-< "THOUGHT-CLOSED")
      (: max "EFFORT-RAISED")
      |([sum] 2 3)|)"#;

    let oracle = ScriptedOracle::answers(&[
        Some("one"), // STAGE-ONE
        Some("two"), // STAGE-TWO
        Some("1"),   // RULE-CHECK over the edge
        Some("a"),   // BRANCH-A
        Some("b"),   // BRANCH-B
        Some("m"),   // MEDIATE
        Some("c"),   // COMPOSED-TAIL
        Some("k"),   // THOUGHT-KEPT
        Some("x"),   // THOUGHT-CLOSED
        Some("e"),   // EFFORT-RAISED
    ]);
    let mut record = empty_record();
    let run = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);

    // Exactly what the program wrote, including the one string `$` assembled.
    let written = [
        "RULE-CHECK",
        "STAGE-ONE",
        "STAGE-TWO",
        "MEDIATE",
        "BRANCH-A",
        "BRANCH-B",
        "COMPOSED-TAIL",
        // Both thought wrappers, which must reach the model as the bare prompt
        // they wrap. A modality that added a word would be the runtime writing
        // prompt text, which is the one thing this file exists to forbid.
        "THOUGHT-KEPT",
        "THOUGHT-CLOSED",
        // And the effort form, for the same reason: a rung is asked for on the
        // wire, never described into the prompt.
        "EFFORT-RAISED",
    ];

    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 10, "the numeric plane fired: {prompts:?}");

    for prompt in &prompts {
        let (head, routed) = split(prompt);
        assert!(
            written.contains(&head),
            "a prompt began with text the program did not write:\n{head:?}"
        );
        let Some(routed) = routed else { continue };
        // Everything routed is a RESULT block. Strip the labels and the
        // answers, and there must be nothing left — no framing, no
        // instruction, no editorial of the runtime's own.
        for line in routed.lines().filter(|line| !line.trim().is_empty()) {
            let is_label = line.starts_with(TRANSPORT[1]) && line.ends_with(':');
            let is_answer = ["one", "two", "a", "b", "m", "c"].contains(&line.trim());
            assert!(
                is_label || is_answer,
                "the runtime added a line of its own to a prompt:\n{line:?}\nin\n{prompt}"
            );
        }
    }
}

#[test]
fn an_invariant_hands_its_check_the_documented_transport() {
    // `@` is the form that broke this, so it gets its own test. The two sides
    // of an edge travel as `RESULT 1` and `RESULT 2` — what a square already
    // hands a mediator — rather than as labels this form invented.
    let oracle = ScriptedOracle::answers(&[Some("first"), Some("second"), Some("1")]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#"(@ "CHECK" (-> "A" "B"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    let check = oracle
        .prompts()
        .into_iter()
        .find(|prompt| prompt.starts_with("CHECK"))
        .expect("the check fired");
    assert!(check.contains("RESULT 1:"), "{check}");
    assert!(check.contains("RESULT 2:"), "{check}");
    for invented in ["BEFORE", "AFTER", "Answer", "You are", "Please"] {
        assert!(
            !check.contains(invented),
            "the runtime authored {invented:?} into a prompt:\n{check}"
        );
    }
}

#[test]
fn the_numeric_plane_speaks_to_no_one() {
    // The plane's whole claim. Anything firing would consume an answer from an
    // oracle that has none, so a passing run is the proof.
    let oracle = ScriptedOracle::answers(&[]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"|([sum] ($ 2 3) (^ 4) (/ 9 38) ([gematria] "text"))|"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(oracle.prompts().is_empty(), "{:?}", oracle.prompts());
    assert!(run.output.is_some());
}
