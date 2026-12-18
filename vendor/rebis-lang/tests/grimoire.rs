//! `std/grimoire` — a wish becomes a spell you keep.
//!
//! The claims worth testing are not that it generates something. They are that
//! a draft is not run until a person says so, that what it asks for is a MACRO
//! and a price rather than a closed program, and that what one round kept
//! reaches the next without entering the record.

mod support;

use rebis_lang::{
    orchestrate_with_inlet, parse, Inlet, ModuleName, ModuleResolver, Received, Record,
    RuntimeLimits,
};
use std::cell::RefCell;
use support::{empty_record, ScriptedOracle};

struct NoModules;

impl ModuleResolver for NoModules {
    fn resolve(&self, _module: &ModuleName) -> Result<Option<String>, String> {
        Ok(None)
    }
}

/// A host that answers every seam from a queue, so a whole session runs
/// unattended and the order of the questions is what the test reads.
struct Person {
    answers: RefCell<Vec<String>>,
    asked: RefCell<usize>,
}

impl Person {
    fn with(answers: &[&str]) -> Self {
        Person {
            answers: RefCell::new(answers.iter().map(|s| (*s).to_string()).collect()),
            asked: RefCell::new(0),
        }
    }
}

impl Inlet for Person {
    fn ask(&self, _label: Option<&str>) -> Option<Received> {
        *self.asked.borrow_mut() += 1;
        let mut queue = self.answers.borrow_mut();
        (!queue.is_empty()).then(|| Received {
            text: queue.remove(0),
            attachments: Vec::new(),
        })
    }
}

fn run(source: &str, answers: &[&str], replies: &[&str]) -> (Option<String>, Vec<String>, usize) {
    let scripted: Vec<Option<&str>> = replies.iter().map(|r| Some(*r)).collect();
    let oracle = ScriptedOracle::answers(&scripted);
    let person = Person::with(answers);
    let mut record: Record = empty_record();
    let result = orchestrate_with_inlet(
        &parse(&format!("((# std/grimoire) {source})")).expect("parse"),
        &mut record,
        &oracle,
        &NoModules,
        &person,
        RuntimeLimits::default(),
        &mut |_| {},
    );
    let asked = *person.asked.borrow();
    (result.output, oracle.prompts(), asked)
}

// ── the seam is where the person is ────────────────────────────────────────

/// A wish costs nothing: it is an obtain, and an obtain fires no model.
#[test]
fn asking_what_to_build_fires_nothing() {
    let (output, prompts, asked) = run("(std-wish)", &["a program that greets"], &[]);
    assert_eq!(output.as_deref(), Some("a program that greets"));
    assert!(
        prompts.is_empty(),
        "a wish must not cost a call: {prompts:?}"
    );
    assert_eq!(asked, 1, "and it asks exactly once");
}

/// A draft is TEXT. This is the property the whole module turns on: `><` would
/// have run it, and a draft nobody has read is what must not run.
#[test]
fn a_draft_is_written_and_not_run() {
    let (output, prompts, _) = run(
        r#"(std-draft "a program that greets")"#,
        &[],
        // If this were `><` the answer would be parsed and RUN, and this
        // deliberately-broken source would be a diagnostic rather than an answer.
        &["(this is not ( valid rebis"],
    );
    assert_eq!(
        output.as_deref(),
        Some("(this is not ( valid rebis"),
        "the draft comes back as text, exactly as answered"
    );
    assert_eq!(prompts.len(), 1, "one firing to draft: {prompts:?}");
    // What it asks for is the whole difference from the module it replaces: a
    // macro with parameters, and a price at the top. A closed program answers
    // one wish and is worth nothing tomorrow.
    assert!(prompts[0].contains("MACRO"), "it asks for a macro");
    assert!(
        prompts[0].contains("costs in firings"),
        "and for what one call spends"
    );
    assert!(
        prompts[0].contains("source only"),
        "the drafting protocol is what was sent"
    );
    // And it does NOT mandate a mediator. That rule is what made the
    // instruction this replaces turn every one-call question into four.
    assert!(
        !prompts[0].contains("at least two independent branches"),
        "a shape is matched to the work, not mandated"
    );
}

/// A spell already in the book reaches the next draft, whole. Genesis carried a
/// sentence about the accepted shape; carrying the source is what lets the next
/// draft adapt rather than compose.
#[test]
fn the_book_reaches_the_next_draft() {
    let (_, prompts, _) = run(r#"(std-draft "a greeter")"#, &[], &["(a draft)"]);
    assert!(
        prompts[0].contains("adapt it rather than starting over"),
        "the draft is offered what already worked: {:?}",
        prompts[0]
    );
}

/// Keeping is free. `($ "spell for " wish …)` reads like string building and is
/// not — `$` fires its join as one prompt, so labelling a spell would have sent
/// the whole source to a model to have a title glued on.
#[test]
fn keeping_a_spell_costs_nothing() {
    // Over a bound value, which is how `std-scribe` hands it over. `!` marks
    // an answer rather than making one.
    let (output, prompts, _) = run(
        r#"(= s "(a spell)" (std-keep-spell s))"#,
        &[],
        &["(a spell)"],
    );
    assert_eq!(output.as_deref(), Some("(a spell)"));
    assert_eq!(
        prompts.len(),
        1,
        "only the binding's own value fired; keeping added nothing: {prompts:?}"
    );
}

/// The correcting loop turns on what the person says and ends when they accept.
#[test]
fn a_note_revises_and_approval_ends_the_settling() {
    let (output, prompts, asked) = run(
        r#"(std-settle "a greeter" "(first draft)")"#,
        &[
            "no, it should ask for a name",
            "add an input seam",
            "yes that is right",
        ],
        // draft judged (2 firings), revised (1), judged again (2).
        &["a", "0", "(second draft)", "b", "1"],
    );
    assert_eq!(
        output.as_deref(),
        Some("(second draft)"),
        "settling answers with the source the person accepted"
    );
    assert_eq!(asked, 3, "asked three times: judge, note, judge");
    assert!(
        prompts
            .iter()
            .any(|p| p.contains("The person who asked for it says")),
        "the note reached the revision: {prompts:?}"
    );
}

// ── the seed is fixed; the plane is not ────────────────────────────────────

/// What a round learned reaches the next round's draft, and does so through the
/// imaginary plane rather than the record.
#[test]
fn a_lesson_crosses_rounds_without_entering_the_record() {
    let mut record: Record = empty_record();
    let before = record.len();
    // draft, then the two firings the approval protocol spends reading the
    // person's answer. Keeping adds none.
    let oracle = ScriptedOracle::answers(&[Some("(a draft)"), Some("x"), Some("1")]);
    let person = Person::with(&["yes"]);
    let source = r#"((# std/grimoire) (std-scribe "a greeter"))"#;
    let result = orchestrate_with_inlet(
        &parse(source).expect("parse"),
        &mut record,
        &oracle,
        &NoModules,
        &person,
        RuntimeLimits::default(),
        &mut |_| {},
    );
    assert_eq!(
        result.output.as_deref(),
        Some("(a draft)"),
        "the settled source crosses out of the space"
    );
    // A space discards its working. Only what crossed is real, so the record
    // grew by the answer and not by the drafting, the judging, or the lesson.
    assert!(
        record.len() - before <= 1,
        "the round's working became evidence: {} new lines",
        record.len() - before
    );
}

/// The file on disk is what it was. Stated as a test because it is the module's
/// central claim and the easiest thing to break by adding a convenience.
#[test]
fn the_book_writes_nothing_anywhere() {
    let source = rebis_lang::std_modules()
        .iter()
        .find(|(name, _)| *name == "std/grimoire")
        .map(|(_, source)| *source)
        .expect("std/grimoire is embedded");
    // No obtain-by-name, which is the only form that could reach a file.
    assert!(
        !source.contains("(&:"),
        "the seed loads no file; it evolves through the plane"
    );
    // And the one place generated code runs is reached only through approval.
    let executed = source.match_indices("'(>< ").count();
    assert_eq!(
        executed, 1,
        "exactly one `><` in the module, in std-cast — reached only through approval"
    );
}

// ── end to end ─────────────────────────────────────────────────────────────

/// The whole arc under a scripted person and a scripted mind: a wish is
/// drafted, approved, cast, and what the cast produced is the answer.
///
/// This is the shape `examples/magic.rebis` runs, minus the loop.
#[test]
fn a_wish_becomes_a_spell_and_the_spell_runs() {
    let oracle = ScriptedOracle::answers(&[
        // the draft, as text — a macro with a price, which is what the
        // instruction asks for
        Some("; greet someone\n; Cost: 1 firing.\n(~ greet (who) ($ \"Greet \" who))\n(greet \"Ada\")"),
        // the approval protocol reading the person's `yes`
        Some("reads as yes"),
        Some("1"),
        // `std-cast` handing the source back for parsing
        Some("(~ greet (who) ($ \"Greet \" who))\n(greet \"Ada\")"),
        // and the spell itself, once it is running
        Some("Hello Ada."),
    ]);
    let person = Person::with(&["yes"]);
    let mut record: Record = empty_record();
    let result = orchestrate_with_inlet(
        &parse(r#"((# std/grimoire) (std-spell "a greeter"))"#).expect("parse"),
        &mut record,
        &oracle,
        &NoModules,
        &person,
        RuntimeLimits::default(),
        &mut |_| {},
    );
    assert_eq!(result.diagnostics, vec![], "the arc ran clean");
    assert_eq!(
        result.output.as_deref(),
        Some("Hello Ada."),
        "the answer is what the CAST produced, not the source of it"
    );
    // The draft was asked for as a macro with a price, and the person was
    // shown it before anything ran.
    let prompts = oracle.prompts();
    assert!(prompts[0].contains("MACRO"), "{:?}", prompts[0]);
    assert!(prompts[0].contains("costs in firings"));
    assert!(
        prompts[1].contains("(~ greet (who)"),
        "the person was shown the source: {:?}",
        prompts[1]
    );
}

/// The session hands each turn to the next. Two wishes, one run.
#[test]
fn a_session_keeps_asking() {
    let spell = "(~ g (w) ($ \"Greet \" w))\n(g \"Ada\")";
    let oracle = ScriptedOracle::answers(&[
        Some(spell),
        Some("yes"),
        Some("1"),
        Some(spell),
        Some("first"),
        Some(spell),
        Some("yes"),
        Some("1"),
        Some(spell),
        Some("second"),
        // the third wish is never answered: the person has gone
        None,
    ]);
    let person = Person::with(&["build a", "yes", "build b", "yes"]);
    let mut record: Record = empty_record();
    let result = orchestrate_with_inlet(
        &parse("((# std/grimoire) (std-session))").expect("parse"),
        &mut record,
        &oracle,
        &NoModules,
        &person,
        RuntimeLimits::default(),
        &mut |_| {},
    );
    // Two full turns ran before the person stopped answering, and the loop is
    // what carried the second one.
    assert!(
        oracle
            .prompts()
            .iter()
            .filter(|p| p.contains("MACRO"))
            .count()
            >= 2,
        "the session drafted only once: {}",
        oracle.prompts().len()
    );
    let _ = result;
}
