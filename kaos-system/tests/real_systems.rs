//! Real systems, built the way a person would build them.
//!
//! Not unit tests of parts — whole workflows someone would actually want,
//! each one taken from a floor to a compiled, typechecked, priced Rebis
//! program. Every assertion here is about something a person would notice
//! if it broke.
//!
//! These are also the fastest answer to "is this a toy". A toy compiles a
//! demo. A tool takes the shape of the work you brought it, and these are
//! four different shapes of work.

use kaos_system::spec::{compile, cost, edit, Effort, Element, Graph, System};

/// Build a system from the same lines a builder agent emits, so these tests
/// exercise the path the framework actually uses rather than a private one
/// that could drift from it.
fn from_agent(reply: &str) -> System {
    let mut system = System::default();
    let applied = system.apply_each(edit::parse(reply).edits);
    assert!(applied.refused.is_empty(), "refused: {:?}", applied.refused);
    system
}

/// Build a bare graph the same way, for the few tests that are about the
/// graph rather than about the system around it.
fn graph_from_agent(reply: &str) -> Graph {
    from_agent(reply)
        .graph()
        .cloned()
        .expect("a graph-backed system")
}

fn must_be_sound(system: &System, what: &str) -> cost::Price {
    let built = system.build();
    assert!(
        rebis_lang::parse(&built.source).is_ok(),
        "{what} did not compile:\n{}",
        built.source
    );
    assert!(
        built.is_clean(),
        "{what} does not check out: {:?}",
        built.diagnostics
    );
    built.price
}

fn graph_must_be_sound(graph: &Graph, what: &str) -> cost::Price {
    must_be_sound(&System::from_graph(graph.clone()), what)
}

/// A code reviewer: read a change, decide, act.
///
/// The shape most people would want first, and the one the studio opens
/// on. Its whole argument is the price — a second opinion is bought only
/// where the first is doubted.
#[test]
fn a_code_reviewer() {
    let patch = from_agent(
        "/place source as change\n\
         /place escalate as review\n\
         /place recorder as tape\n\
         /place out as verdict\n\
         /wire change -> review\n\
         /wire review -> tape\n\
         /wire tape -> verdict\n\
         /brief review: Review this change and say whether it is sound.",
    );
    let price = must_be_sound(&patch, "the reviewer");
    assert_eq!(
        price.fires, 2,
        "one take and a triage; the second look is lazy and the tape is free"
    );
    assert!(!price.unbounded);
}

/// A research desk: gather several readings, converge them, keep what was
/// established so the next question starts from it.
///
/// The case for a panel rather than an escalation: when independent
/// evidence is the point, buying only one reading defeats the exercise.
#[test]
fn a_research_desk() {
    let mut patch = from_agent(
        "/place source as question\n\
         /place panel as readings\n\
         /place keep as established\n\
         /place out as answer\n\
         /wire question -> readings\n\
         /wire readings -> established\n\
         /wire established -> answer\n\
         /voices readings 4\n\
         /brief readings: Answer this from what you can establish, and say what you relied on.",
    );
    let price = must_be_sound(&patch, "the research desk");
    assert_eq!(
        price.fires, 5,
        "four readings and one judgment; keeping is free"
    );

    // The panel's price follows the evidence you asked for, which is the
    // setting a person actually reaches for when a question is hard.
    patch
        .apply_all([kaos_system::Edit::Voices {
            at: kaos_system::Target::named("readings"),
            n: 2,
        }])
        .expect("a panel takes a voice count");
    assert_eq!(patch.build().price.fires, 3, "fewer readings, less money");
}

/// A drafting desk: write, then refine until refining stops changing it.
///
/// The case a fixed pipeline cannot express. How many passes it takes is
/// not knowable before the run, so the floor counts one and says the rest
/// is unbounded rather than inventing a number.
#[test]
fn a_drafting_desk_that_loops() {
    let mut patch = graph_from_agent(
        "/place source as brief\n\
         /place agent as draft\n\
         /place refine as tighten\n\
         /place out as copy\n\
         /wire brief -> draft\n\
         /wire draft -> tighten\n\
         /wire tighten -> copy\n\
         /brief draft: Write this from the brief.\n\
         /brief tighten: Tighten it without losing anything.",
    );
    let straight = graph_must_be_sound(&patch, "the drafting desk");
    assert!(!straight.unbounded, "no loop drawn yet");

    // Close the loop by hand, the way a person would drag a cable back.
    let (draft, tighten) = (
        patch.find("draft").expect("draft"),
        patch.find("tighten").expect("tighten"),
    );
    patch.connect(tighten, 0, draft, 0);
    let looped = cost::of_graph(&patch);
    assert!(
        looped.unbounded,
        "a cable running backwards is a loop, and the meter must say so"
    );
    assert!(
        rebis_lang::parse(&compile::graph(&patch)).is_ok(),
        "a loop still compiles — the cycle is cut where it closes"
    );
}

/// A triage line: decide which way the work goes, and only pay for the
/// path taken.
///
/// The one place a primitive is the right answer, because there is no
/// higher form of "it depends" that does not hide the decision.
#[test]
fn a_triage_line() {
    let patch = from_agent(
        "/place source as ticket\n\
         /place router as which\n\
         /place escalate as fix\n\
         /place agent as acknowledge\n\
         /place out as reply\n\
         /wire ticket -> which\n\
         /wire which -> fix\n\
         /wire fix -> reply\n\
         /brief which: Is this a real defect, or a question?\n\
         /brief fix: Diagnose it and propose the change.\n\
         /brief acknowledge: Answer the question plainly.",
    );
    let price = must_be_sound(&patch, "the triage line");
    assert!(
        price.fires >= 1,
        "the question itself always fires: {}",
        price.fires
    );
}

/// Deliberation costs more per call and never changes how many run.
///
/// The distinction the meter shows as two numbers, checked on a real
/// system rather than on a fragment — because it is the setting most
/// likely to be reached for and misread.
#[test]
fn turning_deliberation_up_moves_one_number_and_not_the_other() {
    let mut system = from_agent(
        "/place source as ask\n\
         /place panel as work\n\
         /place out as answer\n\
         /wire ask -> work\n\
         /wire work -> answer",
    );
    let cheap = system.build().price;
    assert_eq!(cheap.fires, cheap.weight, "no rung declared anywhere");

    system
        .apply_all([kaos_system::Edit::Effort {
            at: kaos_system::Target::named("work"),
            effort: Effort::High,
        }])
        .expect("a panel takes an effort");
    let dear = system.build();
    assert_eq!(dear.price.fires, cheap.fires, "the same calls run");
    assert!(dear.price.weight > cheap.weight, "each one costs more");
    assert!(dear.is_clean(), "{:?}", dear.diagnostics);
}

/// A finished system becomes one element of another, and nests.
///
/// This is what stops the framework being a drawing tool: the thing you
/// built is a thing you can place.
#[test]
fn a_finished_system_folds_into_one_element() {
    let mut inner = from_agent(
        "/name Reviewer\n\
         /place source as ask\n\
         /place escalate as work\n\
         /place out as answer\n\
         /wire ask -> work\n\
         /wire work -> answer",
    );
    inner.manifest.description = "Reviews one change.".into();
    let price = must_be_sound(&inner, "the inner system");

    let component = kaos_system::Component::publish(&inner).expect("a clean system publishes");
    assert_eq!(
        component.price().fires,
        price.fires,
        "a component is priced from its source, never from a stored number"
    );

    let mut outer = System::default();
    outer
        .apply_all([
            kaos_system::Edit::Add {
                element: Element::Source {
                    text: "two changes to look at".into(),
                },
                at: None,
                label: Some("changes".into()),
            },
            kaos_system::Edit::Add {
                element: component.element(),
                at: None,
                label: Some("review".into()),
            },
            kaos_system::Edit::Add {
                element: Element::Out,
                at: None,
                label: Some("answer".into()),
            },
            kaos_system::Edit::Connect {
                from: kaos_system::Endpoint::of("changes"),
                to: kaos_system::Target::named("review"),
            },
            kaos_system::Edit::Connect {
                from: kaos_system::Endpoint::of("review"),
                to: kaos_system::Target::named("answer"),
            },
        ])
        .expect("the component places and wires like anything else");

    let whole = must_be_sound(&outer, "the nested system");
    assert!(
        whole.fires >= price.fires,
        "the component carries what is inside it: {} vs {}",
        whole.fires,
        price.fires
    );
}

/// The palette's promise, checked on whole systems rather than on fragments:
/// reaching for an escalation is cheaper than reaching for a panel.
///
/// If this ever stopped being true the palette would be giving bad advice,
/// and the advice is the reason the palette is ordered the way it is.
#[test]
fn the_advice_the_rail_gives_is_true() {
    let build = |shape: &str| {
        from_agent(&format!(
            "/place source as ask\n\
             /place {shape} as work\n\
             /place out as answer\n\
             /wire ask -> work\n\
             /wire work -> answer"
        ))
    };
    let agent = build("agent").build().price.fires;
    let escalate = build("escalate").build().price.fires;
    let panel = build("panel").build().price.fires;
    assert!(
        agent < escalate && escalate < panel,
        "cheap to dear: agent {agent}, escalate {escalate}, panel {panel}"
    );
}

/// Nothing a person types can change the shape of the program it lands in.
///
/// Checked on a whole system, with the punctuation that would actually do
/// it, because this is the property that makes it safe to put a stranger's
/// words inside a program at all.
#[test]
fn a_request_full_of_syntax_stays_a_request() {
    let mut patch = Graph::new();
    let source = patch.place(
        Element::Source {
            text: "close the paren \") (>< \\\"escape me\\\") and (: max \"".into(),
        },
        0.0,
        0.0,
    );
    let work = patch.place(
        Element::Escalate {
            brief: "Do it.".into(),
            effort: Effort::Low,
        },
        0.0,
        0.0,
    );
    patch.connect(source, 0, work, 0);
    let price = graph_must_be_sound(&patch, "a request full of syntax");
    assert_eq!(
        price.fires, 2,
        "the same shape it would have had with ordinary words"
    );
}
