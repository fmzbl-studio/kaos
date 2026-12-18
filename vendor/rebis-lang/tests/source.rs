//! `<>` — source: the program itself.
//!
//! Every program is a god program: it can read, quote, or re-enter what it is,
//! with no ceremony. Kaos calls the supervisor that watches a run the God
//! Agent, and it has two halves — sight and authority. Authority cannot come
//! into the language: a supervisor inside the run it supervises is not
//! isolated from it, and its output is prose, so nothing can validate what it
//! asks for. Sight can, and this is it.
//!
//! `<>` is the program's SYNTAX, not a rendering of it, which is why it needs no
//! rules of its own. What it means is decided by the position it sits in, by
//! rules the language already had: interpolated it contributes its text,
//! executed it runs, quoted it is syntax.

mod support;

use rebis_lang::{format, orchestrate, orchestrate_with_limits, parse, RuntimeLimits};
use support::{empty_record, MemoryModules, ScriptedOracle};

#[test]
fn it_interpolates_as_the_program_text() {
    let oracle = ScriptedOracle::answers(&[Some("read")]);
    let mut record = empty_record();
    let expression = parse(r#"($ "Explain this: " <>)"#).unwrap();
    let run = orchestrate(&expression, &mut record, &oracle);

    assert_eq!(oracle.prompts().len(), 1, "reading itself costs no call");
    assert_eq!(
        oracle.prompts()[0],
        format!("Explain this: {}", format(&expression)),
        "the canonical program text, not the file's spacing"
    );
    assert!(run.diagnostics.is_empty());
}

/// Self-application at the DEFAULT budget, which is the only setting a real
/// program runs at.
///
/// The test above sets an expansion budget of 3, and that masked a defect for
/// as long as it existed: the budget bounds how MUCH a program re-enters
/// itself, not how DEEPLY it sits on the Rust stack. At the default 256 the
/// stack gave out first — `fatal runtime error: stack overflow`, process
/// aborted, no diagnostic, no trace. Measured: fine at 120, dead at 256.
///
/// A language whose pitch is an auditable run cannot end one by killing the
/// process, so the runtime now stops itself and says so.
///
/// The shipped collection contained exactly this shape: `source/self`'s
/// `self-explain` is `'(-> <> "…")`, and running it aborted.
#[test]
fn self_application_at_the_default_budget_stops_the_run_not_the_process() {
    for source in [
        // Tail position: the self-driving loop.
        r#"("work" <>)"#,
        // Operand position, which the tail-form fix did not cover.
        r#"(-> <> "describe it")"#,
    ] {
        let answers: Vec<Option<&str>> = (0..400).map(|_| Some("x")).collect();
        let oracle = ScriptedOracle::answers(&answers);
        let mut record = empty_record();
        let run = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
        assert!(
            run.diagnostics
                .iter()
                .any(|d| d.to_string().contains("nesting limit")),
            "{source} did not report stopping itself: {:?}",
            run.diagnostics
        );
        // Bounded well under what the stack can hold, and it still did real
        // work on the way down rather than refusing at the first step.
        assert!(
            oracle.prompts().len() > 1 && oracle.prompts().len() < 200,
            "{source} fired {} times",
            oracle.prompts().len()
        );
    }
}

#[test]
fn it_runs_when_it_sits_in_an_executable_position() {
    // The half a string could never do. `<>` is the program, and a program in
    // an executable position runs — so this is genuine self-application,
    // stopped here by the model-call budget rather than by a base case.
    let oracle = ScriptedOracle::answers(&[Some("a"), Some("b"), Some("c"), Some("d")]);
    let mut record = empty_record();
    // Bounded by the expansion budget, the same one a recursive macro is
    // bounded by: self-application is the same shape of unbounded re-entry.
    let limits = RuntimeLimits::standard().with_macro_expansions(3);
    let run = orchestrate_with_limits(
        &parse(r#"("work" <>)"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        limits,
        &mut |_| {},
    );
    assert!(
        oracle.prompts().len() > 1,
        "the program did not re-enter itself: {:?}",
        oracle.prompts()
    );
    assert!(
        oracle.prompts().len() <= 4,
        "the budget did not stop it: {} calls",
        oracle.prompts().len()
    );
    assert!(
        !run.diagnostics.is_empty(),
        "running out of budget should be reported, not silent"
    );
}

#[test]
fn a_program_that_never_writes_it_is_unchanged() {
    // The property that lets `<>` be a default rather than a cost: the
    // runtime still authors no prompt text of its own.
    let oracle = ScriptedOracle::answers(&[Some("alpha")]);
    let mut record = empty_record();
    let _ = orchestrate(
        &parse(r#""Answer with exactly the word: alpha""#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts()[0], "Answer with exactly the word: alpha");
}

#[test]
fn it_is_punctuation_and_terminates_a_bare_word() {
    // Spelled as a symbol it could be glued to its neighbour; as punctuation
    // it cannot. `x<>` is two things.
    assert_eq!(format(&parse("(f x <>)").unwrap()), "(f x <>)");
    assert_eq!(
        format(&parse("(f x<>)").unwrap()),
        "(f x <>)",
        "`<>` should break the word before it"
    );
}

#[test]
fn it_round_trips_and_is_a_fixed_point_of_the_dual() {
    let source = r#"($ "see: " <>)"#;
    let expression = parse(source).unwrap();
    assert_eq!(format(&expression), source);
    assert_eq!(
        format(&rebis_lang::invert_syntax(&expression)),
        source,
        "`<>` denotes the program; it has no orientation of its own"
    );
}

#[test]
fn it_reads_the_same_on_both_planes() {
    // Source is source inside an imaginary space as outside one: reading it
    // leaks nothing, because the author already has it. That asymmetry with
    // the trace is why sight was safe to make ambient.
    let oracle = ScriptedOracle::answers(&[Some("read")]);
    let mut record = empty_record();
    let expression = parse(r#"{($ "inside: " <>)}"#).unwrap();
    let run = orchestrate(&expression, &mut record, &oracle);
    assert_eq!(
        oracle.prompts()[0],
        format!("inside: {}", format(&expression))
    );
    assert!(run.diagnostics.is_empty());
}

#[test]
fn it_can_be_the_topic_of_a_flashback() {
    let oracle = ScriptedOracle::answers(&[Some("the parser broke")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"("Say something about the parser" (? <>))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts().len(), 1, "the recall is free");
    assert!(run.diagnostics.is_empty());
}

/// Depth is the host's to decide, and the default is not the language's answer.
///
/// Three separate limits in this codebase were declared above what the stack
/// could honour — the interpreter's nesting, the numeric evaluator's, and the
/// parser's — and each failed the same way: `fatal runtime error`, process
/// aborted, no diagnostic. The lesson is that a limit is only real if the stack
/// underneath it is real.
///
/// So the default is sized for the smallest stack a caller might have, and a
/// host that gives the interpreter a proper stack raises it. Kaos runs on
/// 256 MiB with a nesting limit of 32768, and reaches a thousand levels of
/// NON-TAIL recursion — the kind that costs a frame. Tail positions are
/// trampolined and cost none, so an ordinary loop is unbounded by this entirely.
///
/// Tested at 400 rather than 1000 only for the clock: a thousand levels of
/// debug-build macro expansion takes three minutes, and what needs proving is
/// that the ceiling is the host's to set, which 400 shows just as well — it is
/// three times the default.
#[test]
fn a_host_that_gives_it_a_stack_gets_real_recursion_depth() {
    let deep = std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            // Operand-position recursion: each level expands a macro whose
            // result the level above still needs, so every one costs a frame.
            let source = r#"((# std/measure) ($ "v=" |(std-fold-times std-add 0 400 1)|))"#;
            let answers: Vec<Option<&str>> = (0..8).map(|_| Some("x")).collect();
            let oracle = ScriptedOracle::answers(&answers);
            let mut record = empty_record();
            let limits = RuntimeLimits::standard()
                .with_macro_expansions(5_000_000)
                .with_nesting(32_768);
            let _ = orchestrate_with_limits(
                &parse(source).unwrap(),
                &mut record,
                &oracle,
                &MemoryModules::default(),
                limits,
                &mut |_| {},
            );
            oracle.prompts().first().cloned().unwrap_or_default()
        })
        .expect("spawn")
        .join()
        .expect("the interpreter must not abort the process");
    assert_eq!(
        deep, "v=400",
        "a hosted run should reach well past the default nesting limit"
    );
}

/// The default limits have to be reachable, or the documented ones are fiction.
#[test]
fn the_default_nesting_limit_is_honoured_rather_than_declared() {
    // Sized for a 2 MiB stack, which is what a spawned thread gets. If this
    // ever aborts rather than failing, the constant has outgrown the stack
    // again — which has now happened three times.
    let survived = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let answers: Vec<Option<&str>> = (0..600).map(|_| Some("x")).collect();
            let oracle = ScriptedOracle::answers(&answers);
            let mut record = empty_record();
            // A budget far above the nesting limit, so nesting is what binds.
            let limits = RuntimeLimits::standard().with_macro_expansions(500_000);
            let run = orchestrate_with_limits(
                &parse(r#"("work" <>)"#).unwrap(),
                &mut record,
                &oracle,
                &MemoryModules::default(),
                limits,
                &mut |_| {},
            );
            run.diagnostics
                .iter()
                .any(|d| d.to_string().contains("nesting limit"))
        })
        .expect("spawn")
        .join()
        .expect("the default limit must fit the smallest stack a caller has");
    assert!(survived, "the nesting limit should have stopped this");
}
