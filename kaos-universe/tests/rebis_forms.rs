//! The framework speaking the whole language: `%?` rescues a refused seal
//! transactionally, `</>` settles a mystery early without escaping a fence,
//! `?#` turns a list a mind wrote into a court, the backtick builds program
//! Angels that carry what they were built for, `+` framing reaches the mind,
//! and `><` lets a mind write the rest of a mystery.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use kaos_universe::ritual::{Casting, Mind};
use kaos_universe::universes::{Registry, Universe};
use support::World;

fn kinds(casting: &Casting) -> Vec<String> {
    casting
        .rites
        .iter()
        .map(|rite| {
            rite.saved()["rite"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

fn described(casting: &Casting) -> String {
    casting
        .rites
        .iter()
        .map(kaos_universe::Rite::describe)
        .collect::<Vec<_>>()
        .join("\n")
}

fn here(label: &str) -> (World, Registry, Universe) {
    let world = World::new(label);
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");
    (world, registry, home)
}

/// A mind that answers from a script, in order, and remembers what it was
/// asked.
struct Scripted {
    answers: RefCell<Vec<String>>,
    asked: RefCell<Vec<String>>,
}

impl Scripted {
    fn new(answers: &[&str]) -> Rc<Self> {
        Rc::new(Self {
            answers: RefCell::new(answers.iter().rev().map(|a| (*a).to_string()).collect()),
            asked: RefCell::new(Vec::new()),
        })
    }
}

impl Mind for Scripted {
    fn ask(&self, prompt: &str, _model: Option<&str>) -> Result<String, String> {
        self.asked.borrow_mut().push(prompt.to_string());
        self.answers
            .borrow_mut()
            .pop()
            .ok_or_else(|| "the script ran out".to_string())
    }
}

// ── %? — a refused seal, rescued ────────────────────────────────────────

#[test]
fn otherwise_undoes_a_refused_attempt_and_plans_the_fallback() {
    let (world, registry, home) = here("otherwise");
    world.found("c3d4", "Docs");
    // Yoking beings of two Archons is refused. The attempt first emanates an
    // Angel — which must not survive the refusal.
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"(otherwise ((emanate "Stray" "Should not exist.")
                           (yoke "a1b2/Builder" "c3d4/Reviewer"))
                          (reveal "Builder and Reviewer serve different Archons."))"#,
        )
        .expect("the rescue plans");
    let described = described(&casting);
    assert!(
        !described.contains("Stray"),
        "the refused attempt left a seal: {described}"
    );
    assert_eq!(kinds(&casting).len(), 1, "{described}");
}

#[test]
fn an_attempt_the_pleroma_accepts_is_kept_and_its_fallback_never_plans() {
    let (world, registry, home) = here("otherwise-kept");
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"(otherwise (emanate "Scout" "Look around.") (emanate "Never" "never"))"#,
        )
        .unwrap();
    assert!(described(&casting).contains("Scout"));
    assert!(!described(&casting).contains("never"));
}

#[test]
fn either_takes_the_first_course_the_pleroma_accepts() {
    let (world, registry, home) = here("either");
    world.found("c3d4", "Docs");
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"(either (yoke "a1b2/A" "c3d4/B")
                       (yoke "a1b2/C" "c3d4/D")
                       (reveal "Mediator: carry word between the two Archons."))"#,
        )
        .unwrap();
    assert_eq!(kinds(&casting).len(), 1, "{}", described(&casting));
    assert!(described(&casting).contains("Mediator"));
}

#[test]
fn an_unrescued_refusal_still_refuses_the_whole_mystery() {
    let (world, registry, home) = here("unrescued");
    world.found("c3d4", "Docs");
    assert!(world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((emanate "Scout" "Look.") (yoke "a1b2/A" "c3d4/B"))"#
        )
        .is_err());
}

// ── </> — settling early, fences still hold ────────────────────────────

#[test]
fn settle_casts_nothing_written_after_it() {
    let (world, registry, home) = here("settle");
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((emanate "First" "One.") (settle "done") (emanate "Second" "Two."))"#,
        )
        .unwrap();
    let described = described(&casting);
    assert!(
        described.contains("First") && !described.contains("Second"),
        "{described}"
    );
}

#[test]
fn settling_inside_a_fence_does_not_escape_it() {
    let (world, registry, home) = here("settle-fence");
    let refused = world.plan(
        &registry,
        &home,
        "a1b2",
        r#"(bounded "1" ((emanate "A" "a") (emanate "B" "b") (settle "done")))"#,
    );
    assert!(
        refused.as_ref().is_err_and(|e| e.contains("bounded to 1")),
        "{refused:?}"
    );
}

#[test]
fn settled_when_carries_on_when_its_flag_is_zero() {
    let (world, registry, home) = here("settled-when");
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((settled-when (has-angel "Nobody") "already") (emanate "Keeper" "Keep."))"#,
        )
        .unwrap();
    assert!(described(&casting).contains("Keeper"));
}

// ── ?# and the backtick — courts a mind lists ──────────────────────────

#[test]
fn staff_from_brings_forth_one_angel_per_role_the_mind_listed() {
    let (world, registry, home) = here("staff-from");
    let mind = Scripted::new(&["1. Seer\n2. Maker\n3. Critic"]);
    let enacted = world
        .enact(
            &registry,
            &home,
            "a1b2",
            r#"(staff-from "Payments" "Move customer money correctly.")"#,
            mind.clone(),
            8,
        )
        .expect("enacts");
    let described = described(&enacted.casting);
    for role in ["Seer", "Maker", "Critic"] {
        assert!(described.contains(role), "{role} missing: {described}");
    }
    assert!(
        described.contains("Move customer money correctly."),
        "every Angel carries the objective the backtick captured: {described}"
    );
    assert_eq!(mind.asked.borrow().len(), 1, "one question");
}

#[test]
fn court_from_writes_a_standing_task_per_role() {
    let (world, registry, home) = here("court-from");
    let mind = Scripted::new(&[
        "- Auditor\n- Clerk",
        "Audit every ledger entry against its source.",
        "Record each entry the day it happens.",
    ]);
    let enacted = world
        .enact(
            &registry,
            &home,
            "a1b2",
            r#"(court-from "Books" "Keep the books true.")"#,
            mind.clone(),
            8,
        )
        .expect("enacts");
    let described = described(&enacted.casting);
    assert!(
        described.contains("Audit every ledger entry"),
        "{described}"
    );
    assert!(described.contains("Record each entry"), "{described}");
    assert_eq!(mind.asked.borrow().len(), 3);
}

// ── + framing reaches the mind; %? around a thought ────────────────────

#[test]
fn a_fates_voice_framing_a_question_reaches_the_mind() {
    let (world, registry, home) = here("framing");
    let mind = Scripted::new(&["A careful objective."]);
    world
        .enact(
            &registry,
            &home,
            "a1b2",
            r#"(= task (+ (prohibition "invent a figure") (ask "Write the Scout's task."))
                 (emanate "Scout" task))"#,
            mind.clone(),
            4,
        )
        .expect("enacts");
    let asked = mind.asked.borrow()[0].clone();
    assert!(asked.contains("Never invent a figure"), "{asked}");
    assert!(asked.contains("Write the Scout's task."), "{asked}");
}

#[test]
fn ask_or_falls_back_when_the_mind_fails() {
    let (world, registry, home) = here("ask-or");
    let mind = Scripted::new(&[]);
    let enacted = world
        .enact(
            &registry,
            &home,
            "a1b2",
            r#"(= task (ask-or "Write the task." '"Look around and report.")
                 (emanate "Scout" task))"#,
            mind,
            4,
        )
        .expect("the fallback plans");
    assert!(described(&enacted.casting).contains("Look around and report."));
}

// ── >< — a mind writes the rest of the mystery ─────────────────────────

#[test]
fn conjure_plans_what_the_mind_wrote_inside_its_fence() {
    let (world, registry, home) = here("conjure");
    let mind = Scripted::new(&[r#"(emanate "Archivist" "Keep the records in order.")"#]);
    let enacted = world
        .enact(
            &registry,
            &home,
            "a1b2",
            r#"(conjure "someone to keep the records")"#,
            mind.clone(),
            4,
        )
        .expect("enacts");
    assert!(described(&enacted.casting).contains("Archivist"));
    let asked = mind.asked.borrow()[0].clone();
    assert!(asked.contains("someone to keep the records"));
    assert!(
        asked.contains("THE PLEROMA"),
        "the mind was given the guide"
    );
}

#[test]
fn conjure_reveals_the_refusal_when_the_mind_writes_something_destructive() {
    let (world, registry, home) = here("conjure-refused");
    world.summon("a1b2", "Old");
    let mind = Scripted::new(&[r#"(annihilate "Old")"#]);
    let enacted = world
        .enact(&registry, &home, "a1b2", r#"(conjure "tidy up")"#, mind, 4)
        .expect("the refusal is revealed, not fatal");
    let described = described(&enacted.casting);
    assert!(!described.contains("erase"), "{described}");
    assert_eq!(kinds(&enacted.casting).len(), 1, "{described}");
}

#[test]
fn planning_a_mystery_that_conjures_refuses_without_a_mind() {
    let (world, registry, home) = here("conjure-plan");
    assert!(kaos_universe::ritual::thinks(r#"(conjure "x")"#));
    assert!(world
        .plan(&registry, &home, "a1b2", r#"(conjure "x")"#)
        .is_err());
}

// ── a program Angel built with a backtick ──────────────────────────────

#[test]
fn a_support_desk_is_declarative_to_cast() {
    let (world, registry, home) = here("desk");
    assert!(!kaos_universe::ritual::thinks(
        r#"(support-desk "Help" "the bookshop")"#
    ));
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"(support-desk "Help" "the bookshop")"#,
        )
        .expect("plans");
    let program = casting
        .rites
        .iter()
        .find_map(|rite| {
            let saved = rite.saved();
            (saved["role"] == "program").then(|| saved["domain"].as_str().unwrap_or("").to_string())
        })
        .expect("a program Angel");
    assert!(
        program.contains("the bookshop"),
        "the product rode into the code: {program}"
    );
    assert!(rebis_lang::parse(&program).is_ok());
}

#[test]
fn the_desks_program_files_each_problem_and_brings_forth_a_fixer_once() {
    let (world, registry, home) = here("desk-perform");
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"(support-desk "Help" "the bookshop")"#,
        )
        .unwrap();
    let program = casting
        .rites
        .iter()
        .find_map(|rite| {
            let saved = rite.saved();
            (saved["role"] == "program").then(|| saved["domain"].as_str().unwrap_or("").to_string())
        })
        .unwrap();
    let mind = Scripted::new(&[
        "0",
        "1. checkout times out\n2. search shows sold-out books",
        "Thanks — both are with an engineer.",
    ]);
    let performed = world
        .perform(
            &registry,
            &home,
            "a1b2",
            &program,
            "Checkout keeps timing out, and search lists books you don't have.",
            mind,
            8,
        )
        .expect("performs");
    assert_eq!(performed.said, "Thanks — both are with an engineer.");
    let saved: String = performed
        .casting
        .rites
        .iter()
        .map(|rite| rite.saved().to_string())
        .collect();
    assert!(saved.contains("Fixer"), "{saved}");
    assert!(saved.contains("checkout times out"), "{saved}");
    assert!(saved.contains("search shows sold-out books"), "{saved}");
    let emanated = performed
        .casting
        .rites
        .iter()
        .filter(|r| r.saved()["rite"] == "invoke")
        .count();
    assert_eq!(
        emanated, 1,
        "the Fixer is brought forth once, then commanded: {saved}"
    );
}

#[test]
fn the_desks_program_closes_at_once_on_spam() {
    let (world, registry, home) = here("desk-spam");
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"(support-desk "Help" "the bookshop")"#,
        )
        .unwrap();
    let program = casting
        .rites
        .iter()
        .find_map(|rite| {
            let saved = rite.saved();
            (saved["role"] == "program").then(|| saved["domain"].as_str().unwrap_or("").to_string())
        })
        .unwrap();
    let mind = Scripted::new(&["1"]);
    let performed = world
        .perform(
            &registry,
            &home,
            "a1b2",
            &program,
            "BUY CHEAP WATCHES",
            mind.clone(),
            8,
        )
        .expect("performs");
    assert!(performed.said.is_empty(), "{:?}", performed.said);
    assert!(performed.casting.rites.is_empty());
    assert_eq!(
        mind.asked.borrow().len(),
        1,
        "nothing after the close was asked"
    );
}
