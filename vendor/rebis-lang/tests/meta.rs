//! `><` — meta: a prompt whose answer is a program, and runs.
//!
//! The completion of `<>`. Source lets a program read what it is; meta lets it
//! write what it will be. Neither needs a rule of its own, because both yield
//! a PROGRAM and the language already knows what a program in an executable
//! position does.
//!
//! This is the one form whose cost cannot be read off the page. Everything the
//! language does to make cost legible — one written prompt is one firing, `$`
//! is free, `%` expands one branch — stops at the boundary of something a
//! model wrote. What holds instead is the expansion budget, the same backstop
//! recursive macros have had all along, and for the same reason: this is
//! structure that was not written down.

mod support;

use rebis_lang::{format, orchestrate, orchestrate_with_limits, parse, RuntimeLimits};
use support::{empty_record, MemoryModules, ScriptedOracle};

#[test]
fn what_it_writes_is_what_runs() {
    // The model answers with a program; that program is what executes, and its
    // answer is the form's answer.
    let oracle = ScriptedOracle::answers(&[
        Some(r#""Answer the generated question""#),
        Some("the generated answer"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(>< "Write a Rebis program.")"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert_eq!(
        oracle.prompts().len(),
        2,
        "the generator, then what it wrote"
    );
    assert!(
        oracle.prompts()[0].contains("Generated subsystems need explicit inputs"),
        "only the meta generator receives the authoring doctrine"
    );
    assert!(oracle.prompts()[0].ends_with("REQUEST:\nWrite a Rebis program."));
    assert_eq!(
        oracle.prompts()[1],
        "Answer the generated question",
        "the written program's own prompt fired"
    );
    assert_eq!(run.output.as_deref(), Some("the generated answer"));
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
}

#[test]
fn ordinary_prompts_do_not_receive_meta_authoring_context() {
    let oracle = ScriptedOracle::answers(&[Some("plain")]);
    let mut record = empty_record();
    let _ = orchestrate(&parse(r#""ordinary node""#).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), &["ordinary node"]);
}

#[test]
fn a_generated_program_can_call_this_program_s_macros() {
    // Expansion is interleaved with execution rather than a pass that has
    // already finished, so what a generator writes runs in the LIVE definition
    // scope. Without that, generated code could only use bare forms.
    let oracle =
        ScriptedOracle::answers(&[Some(r#"(twice "shared")"#), Some("first"), Some("second")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(
            r#"((~ twice (w) (-> ,w ,w))
                (>< "Write a program that calls twice."))"#,
        )
        .unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(
        oracle.prompts().len(),
        3,
        "the generator, then the macro it wrote, twice: {:?}",
        oracle.prompts()
    );
}

#[test]
fn text_that_is_not_a_program_is_reported_never_skipped() {
    // A generator that wrote nonsense and one that legitimately declined are
    // different runs, and nothing downstream could tell them apart.
    let oracle = ScriptedOracle::answers(&[Some("Sure! Here is a program: (((")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(>< "Write a program.")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.output.is_none(), "nothing should have run");
    assert_eq!(run.diagnostics.len(), 1, "{:?}", run.diagnostics);
    let reported = run.diagnostics[0].to_string();
    assert!(reported.contains("not a program"), "{reported}");
    assert!(
        reported.contains("Sure!"),
        "the diagnostic should quote what was written: {reported}"
    );
}

#[test]
fn a_runaway_generator_stops_at_the_expansion_budget() {
    // Cost cannot be read off the page here, so something else has to hold. A
    // program that writes a program that writes a program is bounded by the
    // budget that bounds a recursive macro, because it is the same thing.
    let oracle = ScriptedOracle::results(
        std::iter::repeat_with(|| Ok(Some(r#"(>< "again")"#.to_string())))
            .take(40)
            .collect(),
    );
    let mut record = empty_record();
    let run = orchestrate_with_limits(
        &parse(r#"(>< "Write a program.")"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard().with_macro_expansions(3),
        &mut |_| {},
    );
    assert!(
        oracle.prompts().len() <= 4,
        "the budget did not hold: {} calls",
        oracle.prompts().len()
    );
    assert!(
        !run.diagnostics.is_empty(),
        "running out of budget must be reported"
    );
}

#[test]
fn it_composes_with_the_forms_that_wrap_it() {
    // There is no destructuring, so macro work here is WRAPPING the generator
    // rather than taking its output apart. Inside a space, a generated program
    // runs and leaves no evidence — which is the containment a caller writes
    // rather than one the operator imposes.
    let oracle = ScriptedOracle::answers(&[
        Some(r#""Answer with exactly: phlogiston""#),
        Some("phlogiston"),
        Some("oxygen"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        // `nothing` last, so the generated work is not the space's crossing:
        // a space's own answer is always evidence, however it was produced.
        &parse(r#"({(>< "Write a program.") nothing} "Answer with exactly: oxygen")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert!(
        record.recall("phlogiston", 8, 512).is_empty(),
        "the generated program ran inside the space, so it left no evidence"
    );
}

#[test]
fn it_round_trips_and_is_a_fixed_point_of_the_dual() {
    let source = r#"(>< "write it" "carefully")"#;
    let expression = parse(source).unwrap();
    assert_eq!(format(&expression), source);
    assert_eq!(
        format(&rebis_lang::invert_syntax(&expression)),
        source,
        "its operands are a prompt, so it is fixed like `$`"
    );
}

#[test]
fn it_needs_something_to_write_about() {
    assert!(parse("(><)").is_err());
}

// ── a program that rewrites itself ──────────────────────────────────────────

#[test]
fn a_program_can_write_and_run_a_new_version_of_itself() {
    // `<>` reads what the program is, `><` writes what it will be, and the
    // written thing runs. That is self-rewriting, entire, in one form.
    let oracle = ScriptedOracle::answers(&[
        Some(r#""the improved prompt""#),
        Some("the improved answer"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(>< ($ "Rewrite this program to be better: " <>))"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert!(
        oracle.prompts()[0].contains("Rewrite this program"),
        "the generator read the program: {:?}",
        oracle.prompts()[0]
    );
    assert!(
        oracle.prompts()[0].contains("><"),
        "and what it read was this program's own source"
    );
    assert_eq!(
        oracle.prompts()[1],
        "the improved prompt",
        "the rewritten program is what ran"
    );
    assert_eq!(run.output.as_deref(), Some("the improved answer"));
}

#[test]
fn a_rewrite_does_not_compound_within_one_run() {
    // The limit worth knowing. `<>` is the RUN's program, so a generated
    // program that reads `<>` reads the original — not the version it is.
    // Rewriting therefore proposes a successor; it does not become one, and a
    // chain of improvements has to cross a run boundary to accumulate.
    let oracle =
        ScriptedOracle::answers(&[Some(r#"($ "second generation saw: " <>)"#), Some("done")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(>< "FIRST GENERATION")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert!(
        oracle.prompts()[1].contains("FIRST GENERATION"),
        "the generated program's `<>` should still be the run's own program: {:?}",
        oracle.prompts()[1]
    );
}

#[test]
fn rewrites_ratchet_through_the_plane_rather_than_through_the_root() {
    // The composition that makes self-improvement accumulate without `<>` ever
    // moving. Each attempt is made inside a space, so it leaves no evidence;
    // each marks what it learned to the PLANE, so the next attempt reads it;
    // and `<>` stays the run's own program, so every attempt begins from the
    // same reviewed base rather than from an unreviewed descendant.
    //
    // That is hill-climbing with memory, and it is the reason `<>` does not
    // need to be rebound inside generated code: the thing that has to
    // accumulate is what was LEARNED, not what was last written.
    let attempt = r#"{(! (>< ($ "Rewrite. Avoid: " (? attempt) " Program: " <>))) nothing}"#;
    let source = format!(r#"({attempt} {attempt} "the real work")"#);
    let oracle = ScriptedOracle::answers(&[
        Some(r#""v2 prompt""#),
        Some("attempt one failed: too literal"),
        Some(r#""v3 prompt""#),
        Some("attempt two failed: too vague"),
        Some("the real answer"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(&parse(&source).unwrap(), &mut record, &oracle);

    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    let prompts = oracle.prompts();
    assert!(
        !prompts[0].contains("failed"),
        "the first attempt had nothing to avoid yet: {:?}",
        prompts[0]
    );
    assert!(
        prompts[2].contains("attempt one failed: too literal"),
        "the second attempt did not read the first one's lesson: {:?}",
        prompts[2]
    );
    assert!(
        prompts[0].contains("(>< ($ \"Rewrite."),
        "every attempt reads the same original program"
    );
    assert_eq!(
        record.len(),
        1,
        "only the real work is evidence — no attempt, no lesson, no generated program"
    );
    assert!(run.kept.is_empty(), "and nothing outlives the run");
}

#[test]
fn whole_program_iteration_is_not_bounded_by_the_host_stack() {
    // `<>` and `><` are TAIL forms: they hand a program straight back with
    // nothing left to do. The spec makes this normative — a runtime must not
    // impose a depth limit on tail position beyond its stated budgets — and a
    // Rebis loop over the whole program is built from exactly these.
    //
    // Written as ordinary recursion (which it was, at first) this overflowed
    // the host stack long before any budget was consulted. Two thousand
    // rounds is far past that and finishes.
    let rounds = 2000;
    let mut answers: Vec<Option<&str>> = Vec::new();
    for _ in 0..rounds {
        answers.push(Some("0")); // the gate: not finished, go round again
    }
    answers.push(Some("1")); // finished
    answers.push(Some("done")); // and the branch it selects then fires
    let oracle = ScriptedOracle::answers(&answers);
    let mut record = empty_record();
    let run = orchestrate_with_limits(
        // A bare `%` whose zero branch is the program: the minimal loop.
        &parse(r#"(% "Finished?" "done" <>)"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard()
            .with_macro_expansions(rounds + 10)
            .with_model_calls(rounds + 10),
        &mut |_| {},
    );
    assert_eq!(
        run.output.as_deref(),
        Some("done"),
        "the loop did not reach its stop condition: {:?}",
        run.diagnostics
    );
    assert!(
        oracle.prompts().len() > 1000,
        "only {} rounds ran",
        oracle.prompts().len()
    );
}

#[test]
fn the_operator_is_spelled_only_one_way() {
    // `@` was the meta operator's earlier spelling. Left in the lexer it stayed
    // a silent alias — `(@ "x")` parsed as `(>< "x")` — which is the worst kind
    // of leftover: undocumented, working, and discoverable only by accident.
    // `@` is the invariant operator now, so this is a malformed invariant —
    // reported — rather than a generator that quietly fires a model.
    let error = parse(r#"(@ "write a program")"#).unwrap_err();
    assert!(error.message.contains("scope it holds over"), "{error}");
}
