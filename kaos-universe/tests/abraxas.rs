//! Abraxas: plain words in, a planned ritual out, the planner as the only
//! authority.
//!
//! The model here is an author, not an authority — so the thing worth testing
//! is not what it writes but what happens to what it writes. It is given the
//! framework and the Universe as it stands, its ritual is planned before
//! anything happens, and a refusal comes back to it with the reason attached.

mod support;

use std::cell::RefCell;

use kaos_universe::abraxas::{attempts, consult, scripture};
use kaos_universe::cosmos::Cosmos;
use kaos_universe::universes::Registry;
use kaos_universe::{law, Law, Rite};
use support::World;

/// A scripted model: each call answers the next line of the tape, and every
/// prompt it was shown is kept so a test can assert what it was told.
struct Scripted {
    answers: RefCell<Vec<String>>,
    asked: RefCell<Vec<String>>,
}

impl Scripted {
    fn new(answers: &[&str]) -> Self {
        Self {
            answers: RefCell::new(answers.iter().rev().map(|a| (*a).to_string()).collect()),
            asked: RefCell::new(Vec::new()),
        }
    }

    fn ask(&self) -> impl Fn(&str, &str) -> Result<String, String> + '_ {
        move |_system: &str, user: &str| {
            self.asked.borrow_mut().push(user.to_string());
            self.answers
                .borrow_mut()
                .pop()
                .ok_or_else(|| "the tape ran out".to_string())
        }
    }

    fn turns(&self) -> usize {
        self.asked.borrow().len()
    }
}

/// The failure this whole audit started from, replayed.
///
/// Asked for a business plan, Abraxas wrote `(in-universe (forbid …))` and was
/// refused three times running, because it had been told the *name* of every
/// rite and the arity of none, and because the law module's header taught it
/// that those two rites nest. Both halves are now closed: the scripture says
/// how each rite is called, and the composition the header shows is the one
/// that plans.
#[test]
fn the_call_that_was_refused_is_the_one_the_scripture_now_teaches() {
    let world = World::new("abraxas-arity");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("origin-works", "Origin Works").unwrap();
    world.found("a1b2", "Kaos");
    let cosmos = Cosmos::read_in(&world.store, &registry);

    let text = scripture(&registry, &cosmos, &universe, "a1b2");
    assert!(
        text.contains("(in-aeon where name text)"),
        "the scripture must say a Fate's reach takes three arguments"
    );
    assert!(text.contains("(in-every-aeon name text)"));
    assert!(
        text.contains("(prohibition what)"),
        "and name the voice that goes inside one"
    );

    // The call that failed, and the call that replaces it.
    let model = Scripted::new(&[
        "I bind this God against invention.\n```rebis\n((# pleroma/fate) (in-aeon \"origin\" (prohibition \"invent a figure\")))\n```",
        "Repaired.\n```rebis\n((# pleroma/fate) (in-every-aeon \"invention\" (prohibition \"invent a figure\")))\n```",
    ]);
    let vision = consult(
        "write me a business plan",
        &registry,
        &cosmos,
        &universe,
        "a1b2",
        &model.ask(),
    )
    .expect("the second attempt plans");

    assert_eq!(model.turns(), 2);
    assert_eq!(vision.retries.len(), 1);
    let (_, refusal) = &vision.retries[0];
    assert!(
        refusal.contains("arity mismatch") && refusal.contains("in-aeon"),
        "the first attempt is refused exactly as it was in the report: {refusal}"
    );
    assert!(
        model.asked.borrow()[1].contains(refusal),
        "and the refusal is handed back verbatim, or the model is repairing blind"
    );
    assert!(vision.acts());
    assert!(vision
        .casting
        .as_ref()
        .unwrap()
        .rites
        .iter()
        .all(|rite| matches!(rite, Rite::Decree { .. })));
}

/// Abraxas is told the Universe as it actually is — every universe, every God,
/// every law in force — because a ritual that names something that is not
/// there is a refused ritual, and the model has no other way to know.
#[test]
fn the_scripture_describes_the_universe_as_it_stands() {
    let world = World::new("abraxas-state");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("works", "Works").unwrap();
    let sandbox = registry.create("trial", "Trial").unwrap();
    law::decree(
        &universe,
        &Law::new("evidence", "Show the command output.", &universe.id),
    )
    .unwrap();
    registry
        .bond(
            &universe,
            &sandbox,
            &kaos_universe::Flow::parse_set("memory").unwrap(),
        )
        .unwrap();
    world.found("a1b2", "Ledger");
    universe.admit("a1b2").unwrap();
    let cosmos = Cosmos::read_in(&world.store, &registry);

    let text = scripture(&registry, &cosmos, &universe, "a1b2");
    assert!(text.contains("Active Aeon: Works (works)"));
    assert!(text.contains("aeon trial (Trial)"));
    assert!(text.contains("in syzygy with trial(memory)"));
    assert!(
        text.contains("Show the command output."),
        "laws in force are shown"
    );
    assert!(
        text.contains("archon a1b2"),
        "and so is every Archon in the active Aeon"
    );
    assert!(
        text.contains("Angels named plainly belong to Archon a1b2"),
        "and which God an unqualified name addresses"
    );
}

/// A model that never writes a ritual this Universe accepts fails loudly,
/// having changed nothing. The alternative — a half-applied plan — is the one
/// outcome the whole design exists to rule out.
///
/// A mind that keeps trying is given every attempt it was promised. A mind
/// that answers with the ritual it was just shown a refusal for is not trying:
/// the next pass reads the same prompt and has the same reason to write the
/// same thing, and every pass carries the whole framework — some five thousand
/// tokens, and on a local mind minutes — to arrive at the refusal it already
/// has. So the promise is every attempt the model can use, not every attempt
/// it can spend.
#[test]
fn a_model_that_only_writes_nonsense_changes_nothing_and_says_so() {
    let world = World::new("abraxas-nonsense");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("works", "Works").unwrap();
    world.found("a1b2", "Ledger");
    let cosmos = Cosmos::read_in(&world.store, &registry);

    // Nonsense, but different nonsense each time: the model is working at it.
    let tape: Vec<String> = (0..attempts())
        .map(|n| format!("No.\n```rebis\n((# pleroma/core) (command \"Nobody{n}\" \"work\"))\n```"))
        .collect();
    let borrowed: Vec<&str> = tape.iter().map(String::as_str).collect();
    let model = Scripted::new(&borrowed);
    let error = consult("do it", &registry, &cosmos, &universe, "a1b2", &model.ask()).unwrap_err();

    assert_eq!(
        model.turns(),
        attempts(),
        "it is given exactly the attempts it is promised"
    );
    assert!(error.contains("could not write a ritual"));
    assert!(law::read(&universe).is_empty(), "and nothing happened");
    assert!(
        kaos_universe::Chronicle::open(&universe).is_empty(),
        "not even a fact: a plan is not a deed"
    );

    // The same nonsense every time is a circle, and it is left at the repeat.
    let same = "No.\n```rebis\n((# pleroma/core) (command \"Nobody\" \"work\"))\n```";
    let circling = Scripted::new(&vec![same; attempts()]);
    let error = consult(
        "do it",
        &registry,
        &cosmos,
        &universe,
        "a1b2",
        &circling.ask(),
    )
    .unwrap_err();
    assert_eq!(circling.turns(), 2, "the repeat ends it, not the tape");
    assert!(error.contains("same ritual twice"), "{error}");
    assert!(
        law::read(&universe).is_empty(),
        "and still nothing happened"
    );
}

/// A question is answered, not acted on. An interface that silently turned
/// "how many Gods are there" into a ritual would be a different, worse object.
#[test]
fn a_question_is_answered_without_a_ritual() {
    let world = World::new("abraxas-question");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("works", "Works").unwrap();
    let cosmos = Cosmos::read_in(&world.store, &registry);

    let model = Scripted::new(&["Two Gods, one of them asleep."]);
    let vision = consult(
        "how many gods are there",
        &registry,
        &cosmos,
        &universe,
        "",
        &model.ask(),
    )
    .unwrap();
    assert_eq!(model.turns(), 1);
    assert!(vision.casting.is_none());
    assert!(!vision.acts());
    assert_eq!(vision.speech, "Two Gods, one of them asleep.");
}

/// An empty request is refused before a model is fired. The cheapest turn is
/// the one that does not happen.
#[test]
fn an_empty_request_never_reaches_a_model() {
    let world = World::new("abraxas-empty");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("works", "Works").unwrap();
    let cosmos = Cosmos::read_in(&world.store, &registry);

    let model = Scripted::new(&["should never be read"]);
    assert!(consult("   ", &registry, &cosmos, &universe, "", &model.ask()).is_err());
    assert_eq!(model.turns(), 0);
}

/// The ritual is read out of the answer whether or not the model fenced it,
/// and prose that merely mentions parentheses is not mistaken for code.
#[test]
fn the_ritual_is_found_in_whatever_shape_the_model_answers_in() {
    let fenced = kaos_universe::abraxas::split_public(
        "Here is the plan.\n```rebis\n((# pleroma/fate) (constitution))\n```\nThat is all.",
    );
    assert_eq!(
        fenced.1.as_deref(),
        Some("((# pleroma/fate) (constitution))")
    );
    assert!(fenced.0.starts_with("Here is the plan."));

    let bare = kaos_universe::abraxas::split_public("((# pleroma/fate) (constitution))");
    assert_eq!(bare.1.as_deref(), Some("((# pleroma/fate) (constitution))"));
    assert!(bare.0.is_empty());

    let prose = kaos_universe::abraxas::split_public("I would found a God (a big one) for this.");
    assert_eq!(prose.1, None);
}

/// Abraxas is a conversation: what was said before is carried into the next
/// turn, the doctrine stays byte-identical, and the transcript is laid out as
/// an append-only anchor a provider can cache.
#[test]
fn abraxas_remembers_the_conversation_across_turns() {
    use kaos_universe::abraxas::{converse, Chat};
    let world = World::new("abraxas-chat");
    let sessions = world.store.join("sessions");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("works", "Works").unwrap();
    let cosmos = Cosmos::read_in(&world.store, &registry);

    let seen: RefCell<Vec<(String, String, String)>> = RefCell::new(Vec::new());
    let tape = RefCell::new(vec![
        "Noted: the ledger team is called Ledger.",
        "It is called Ledger.",
    ]);
    let ask = |system: &str, prompt: &kaos_core::tiers::Tiered| {
        seen.borrow_mut().push((
            system.to_string(),
            prompt.anchored.clone(),
            prompt.live.clone(),
        ));
        Ok(tape.borrow_mut().remove(0).to_string())
    };

    let mut chat = Chat::open_in(&sessions, "abraxas");
    converse(
        &mut chat,
        "call the ledger team Ledger",
        &registry,
        &cosmos,
        &universe,
        "",
        &ask,
    )
    .unwrap();
    let mut chat = Chat::open_in(&sessions, "abraxas");
    assert_eq!(chat.turns().len(), 2, "the exchange is durable");
    converse(
        &mut chat,
        "what is the team called?",
        &registry,
        &cosmos,
        &universe,
        "",
        &ask,
    )
    .unwrap();

    let seen = seen.borrow();
    assert_eq!(
        seen[0].0, seen[1].0,
        "the system prompt never changes between turns"
    );
    assert!(seen[0].0.contains("THIS IS ONE LONG CONVERSATION"));
    assert!(
        seen[1].1.contains("call the ledger team Ledger"),
        "the earlier turn is carried"
    );
    assert!(
        seen[1].1.starts_with(&seen[0].1),
        "and the anchor only ever grows at the end"
    );
    assert!(
        seen[1].2.contains("THE PLEROMA AS IT IS"),
        "the state rides in the live tail"
    );
    assert!(
        !seen[1].1.contains("THE PLEROMA AS IT IS"),
        "never in the cached transcript"
    );
}

/// A `recall` block is answered from the durable session and the model is
/// asked again; a `keep` is carried into every later turn. Neither is ever
/// mistaken for a ritual.
#[test]
fn abraxas_recalls_and_keeps_without_touching_the_universe() {
    use kaos_universe::abraxas::{converse, Chat};
    let world = World::new("abraxas-recall");
    let sessions = world.store.join("sessions");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("works", "Works").unwrap();
    let cosmos = Cosmos::read_in(&world.store, &registry);

    let mut chat = Chat::open_in(&sessions, "abraxas");
    chat.record("the budget ceiling is forty dollars a day", "Understood.")
        .unwrap();

    let lives: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let tape = RefCell::new(vec![
        "```recall\n{\"query\": \"budget ceiling\"}\n```",
        "Forty dollars a day.\n```keep\n{\"text\": \"budget ceiling: $40/day\"}\n```",
        "Still forty.",
    ]);
    let ask = |_: &str, prompt: &kaos_core::tiers::Tiered| {
        lives.borrow_mut().push(prompt.live.clone());
        Ok(tape.borrow_mut().remove(0).to_string())
    };

    let vision = converse(
        &mut chat,
        "what was the budget?",
        &registry,
        &cosmos,
        &universe,
        "",
        &ask,
    )
    .unwrap();
    assert!(vision.casting.is_none(), "memory blocks are not rituals");
    assert_eq!(vision.speech, "Forty dollars a day.");
    assert!(lives.borrow()[1].contains("RECALL RETURNED"));
    assert!(
        lives.borrow()[1].contains("forty dollars a day"),
        "the recall found the old turn"
    );

    converse(
        &mut chat, "and now?", &registry, &cosmos, &universe, "", &ask,
    )
    .unwrap();
    assert!(
        lives.borrow()[2].contains("budget ceiling: $40/day"),
        "the kept note rides along"
    );
    assert!(
        !chat
            .turns()
            .iter()
            .any(|turn| turn.text.contains("```keep")),
        "tool blocks are not remembered"
    );
    assert!(law::read(&universe).is_empty());
}

/// The second refusal from the field: a ritual that forgot its imports.
///
/// Asked to plan an open-source launch, Abraxas wrote `council`, `command`,
/// `yoke`, `require` and `inscribe` with no `(# pleroma/…)` line, and every
/// one came back "undefined macro". The framework is now always in scope, so
/// the same ritual plans on the first attempt.
#[test]
fn a_ritual_that_forgot_its_imports_still_plans() {
    let world = World::new("abraxas-imports");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("works", "Works").unwrap();
    world.found("a1b2", "Thoth");
    let cosmos = Cosmos::read_in(&world.store, &registry);

    let model = Scripted::new(&[
        "I found Launch.\n```rebis\n((council \"Launch\" \"Plan the open-source launch of Kaos and Rebis.\" \"Researcher\" \"Writer\" \"Critic\")\n (command \"Launch\" \"Begin.\")\n (yoke \"Researcher\" \"Writer\")\n (require \"rigor\" \"attach acceptance criteria and a risk register\")\n (inscribe \"Launch plan\" \"The plan, as a program.\" '(-> \"research\" \"write\")))\n```",
    ]);
    let vision = consult(
        "launch kaos open source",
        &registry,
        &cosmos,
        &universe,
        "a1b2",
        &model.ask(),
    )
    .expect("the framework is in scope without an import");
    assert_eq!(model.turns(), 1, "no attempt is spent on a missing import");
    assert!(vision.retries.is_empty());
    let rites = &vision.casting.as_ref().unwrap().rites;
    assert!(rites.iter().any(|rite| matches!(rite, Rite::Decree { .. })));
    assert!(rites.iter().any(|rite| matches!(rite, Rite::Bind { .. })));
    assert!(rites
        .iter()
        .any(|rite| matches!(rite, Rite::Inscribe { .. })));
}

/// A repair is shown every attempt so far, not only the last one.
///
/// A model that is handed one refusal at a time cannot tell an attempt it has
/// already made from a new idea, so it writes the same refused rite until the
/// budget runs out. This is the difference between six attempts and one
/// attempt made six times.
#[test]
fn every_refusal_so_far_is_carried_into_the_next_attempt() {
    let world = World::new("abraxas-repair");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.create("works", "Works").unwrap();
    world.found("a1b2", "Ledger");
    let cosmos = Cosmos::read_in(&world.store, &registry);

    // Two different wrong rituals, then one that plans.
    let model = Scripted::new(&[
        "One.\n```rebis\n((# pleroma/core) (command \"Nobody\" \"work\"))\n```",
        "Two.\n```rebis\n((# pleroma/fate) (in-aeon \"origin\" \"invention\" (forbid \"invention\" \"invent a figure\")))\n```",
        "Three.\n```rebis\n((# pleroma/fate) (forbid \"invention\" \"invent a figure\"))\n```",
    ]);
    let vision = consult(
        "keep everyone honest",
        &registry,
        &cosmos,
        &universe,
        "a1b2",
        &model.ask(),
    )
    .expect("the third attempt plans");

    assert_eq!(model.turns(), 3);
    assert_eq!(vision.retries.len(), 2);
    let third = &model.asked.borrow()[2];
    assert!(
        third.contains("ATTEMPT 1") && third.contains("ATTEMPT 2"),
        "the third attempt sees both of the attempts before it"
    );
    for (source, error) in &vision.retries {
        assert!(third.contains(source.trim()), "each ritual is shown back");
        assert!(third.contains(error.trim()), "beside why it was refused");
    }
    assert!(
        third.contains("a DIFFERENT rite"),
        "and is told what a repeated refusal means"
    );
    assert!(vision.acts());
}

/// How hard Abraxas tries, and for how long, are settings — and a ritual
/// refused costs nothing, so the defaults are generous rather than careful.
#[test]
fn how_long_and_how_often_abraxas_tries_is_configurable() {
    use kaos_universe::abraxas::{timeout, ATTEMPTS, MAX_ATTEMPTS, TIMEOUT_S};

    // The defaults hold on a machine that has said nothing about either. A
    // machine whose config file names one is not wrong, so it is not asserted
    // against here.
    if kaos_core::config::value("KAOS_ABRAXAS_ATTEMPTS").is_none() {
        assert_eq!(attempts(), ATTEMPTS, "the default, with nothing set");
    }
    if ["KAOS_ABRAXAS_TIMEOUT_S", "KAOS_CHAT_TIMEOUT_S"]
        .iter()
        .all(|key| kaos_core::config::value(key).is_none())
    {
        assert_eq!(timeout().as_secs(), TIMEOUT_S);
    }
    std::env::set_var("KAOS_ABRAXAS_ATTEMPTS", "9");
    std::env::set_var("KAOS_ABRAXAS_TIMEOUT_S", "2400");
    assert_eq!(attempts(), 9);
    assert_eq!(timeout().as_secs(), 2400);

    std::env::set_var("KAOS_ABRAXAS_ATTEMPTS", "500");
    assert_eq!(attempts(), MAX_ATTEMPTS, "a ceiling is still a ceiling");
    std::env::set_var("KAOS_ABRAXAS_ATTEMPTS", "nonsense");
    assert_eq!(attempts(), ATTEMPTS);

    // With nothing of its own, one Abraxas turn is at least as long as a chat
    // turn — never shorter, since it is strictly more work.
    std::env::remove_var("KAOS_ABRAXAS_TIMEOUT_S");
    std::env::set_var("KAOS_CHAT_TIMEOUT_S", "1200");
    assert_eq!(timeout().as_secs(), 1200);

    std::env::remove_var("KAOS_ABRAXAS_ATTEMPTS");
    std::env::remove_var("KAOS_CHAT_TIMEOUT_S");
}
