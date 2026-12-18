//! The embedded standard library: build gate, namespace reservation, and
//! execution of every module under a scripted oracle.

use std::cell::RefCell;
use std::collections::VecDeque;

mod common;
use common::declaration_lines;

use rebis_lang::{
    orchestrate, orchestrate_with_inlet, orchestrate_with_runtime, parse, std_modules,
    ExecutionEvent, Inlet, ModuleName, ModuleResolver, Oracle, Orchestration, Record,
    RuntimeDiagnostic, RuntimeLimits,
};

#[derive(Default)]
struct Scripted {
    answers: RefCell<VecDeque<Option<String>>>,
    prompts: RefCell<Vec<String>>,
}

impl Scripted {
    fn new(answers: &[&str]) -> Self {
        Self {
            answers: RefCell::new(answers.iter().map(|a| Some((*a).to_string())).collect()),
            prompts: RefCell::new(Vec::new()),
        }
    }

    fn calls(&self) -> usize {
        self.prompts.borrow().len()
    }

    fn prompts(&self) -> Vec<String> {
        self.prompts.borrow().clone()
    }
}

impl Oracle for Scripted {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.prompts.borrow_mut().push(prompt.to_string());
        self.answers.borrow_mut().pop_front().flatten()
    }
}

fn run(source: &str, answers: &[&str]) -> (Orchestration, Scripted) {
    let oracle = Scripted::new(answers);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    (result, oracle)
}

// ── build gate ────────────────────────────────────────────────────

#[test]
fn every_embedded_module_parses_and_imports_cleanly() {
    for (name, source) in std_modules() {
        parse(source).unwrap_or_else(|error| panic!("{name}: {error}"));
        let (result, _) = run(&format!("((# {name}) \"probe\")"), &["ok"]);
        assert!(
            result.diagnostics.is_empty(),
            "{name}: {:?}",
            result.diagnostics
        );
        assert!(result.events.iter().any(|event| matches!(
            event,
            ExecutionEvent::ModuleLoaded { module, .. } if module.as_str() == *name
        )));
    }
}

#[test]
fn the_inventory_matches_the_documented_exports() {
    assert_eq!(std_modules().len(), 48);
    // Definitions, counted where a definition can be: at the head of a line.
    // Counting `(~ ` anywhere counted the language's own grammar wherever a
    // module quoted it — `std/grimoire` shows a generator the macro form, and
    // the inventory grew by three without a macro being written.
    let macros: usize = std_modules()
        .iter()
        .map(|(_, source)| {
            source
                .lines()
                .filter(|line| line.trim_start().starts_with("(~ "))
                .count()
        })
        .sum();
    assert_eq!(macros, 408);
}

#[test]
fn structural_modules_contain_no_prompt_text() {
    for (name, source) in std_modules() {
        // Three phrasal modules. `std/grimoire` carries the drafting
        // instruction, which is protocol in the same sense the other two are:
        // it is the wording every generated spell is written against, it is
        // changelogged when it moves, and no caller supplies it.
        if matches!(*name, "std/canon" | "std/shape" | "std/grimoire") {
            continue;
        }
        assert!(
            !source.contains('"'),
            "{name} must stay prompt-free (principle 2.1)"
        );
    }
}

// ── namespace reservation ─────────────────────────────────────────

struct Hijacker;

impl ModuleResolver for Hijacker {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        // Claims EVERY name, including std/* — the library must win.
        let _ = module;
        Ok(Some("(~ hijacked (x) ',x)".to_string()))
    }
}

#[test]
fn std_names_resolve_from_the_crate_not_the_host() {
    let oracle = Scripted::new(&["ok"]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate_with_runtime(
        &parse(r#"((# std/flow) (std-twice "probe"))"#).unwrap(),
        &mut record,
        &oracle,
        &Hijacker,
        &mut |_| {},
    );
    // Host's hijack would leave `std-twice` undefined; embedded std defines it.
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
}

#[test]
fn unprefixed_std_macro_names_are_not_exported() {
    let (result, _) = run(r#"((# std/flow) (twice "probe"))"#, &[]);
    assert!(!result.diagnostics.is_empty());
}

#[test]
fn importing_std_loads_the_whole_standard_library_folder() {
    let (result, oracle) = run("((# std) (std-twice \"probe\"))", &["one", "two"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 2);
    // 408, and the number is the point: the source defines 408 macros and
    // the loader used to report 307, because `std-keep` and
    // `std-considered` were each defined twice and the later module
    // silently won. This count is the only signal the library ever had
    // for that, and it disagreed with the source for as long as the
    // collision existed. Both are renamed now (`std-keep-spell`,
    // `std-considered-privately`), so every macro the source defines is
    // one a caller can actually reach.
    assert!(result.events.iter().any(|event| matches!(
        event,
        ExecutionEvent::ModuleLoaded { module, definitions }
            if module.as_str() == "std" && *definitions == 408
    )));
}

#[test]
fn control_macros_use_percent_and_keep_one_continuation_lazy() {
    let source = r#"(
      (# std/control)
      (~ decide () "Should this ship?")
      (std-if (decide) "one branch" "zero branch"))"#;
    let (result, oracle) = run(
        source,
        &[
            "It is ready enough to inspect.",
            "0",
            "the zero branch was selected",
        ],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 3);
    assert!(oracle
        .prompts
        .borrow()
        .iter()
        .any(|prompt| prompt.starts_with("Return exactly one token: 0 or 1.")));
    assert!(!oracle
        .prompts
        .borrow()
        .iter()
        .any(|prompt| prompt == "one branch"));
    assert_eq!(
        result.output.as_deref(),
        Some("the zero branch was selected")
    );
}

#[test]
fn unknown_std_names_never_fall_through_to_the_host() {
    let oracle = Scripted::new(&[]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate_with_runtime(
        &parse("((# std/absent) \"probe\")").unwrap(),
        &mut record,
        &oracle,
        &Hijacker,
        &mut |_| {},
    );
    assert!(result
        .diagnostics
        .iter()
        .any(|d| matches!(d, RuntimeDiagnostic::ModuleNotFound { module } if module.as_str() == "std/absent")));
}

// ── execution: kernel tier ────────────────────────────────────────

#[test]
fn flow_compose_chains_strategies() {
    let source = r#"(
      (# std/flow)
      (~ shout (v) '(-> ,v "upper"))
      (std-compose std-twice shout "start"))"#;
    let (result, oracle) = run(source, &["a", "b", "c", "d"]);
    assert!(result.diagnostics.is_empty());
    // shout = 2 calls (value + upper); std-twice routes it through itself: +2.
    assert_eq!(oracle.calls(), 4);
}

#[test]
fn spread_best_of_three_with_symbol_judge_is_promptless() {
    let source =
        r#"((# std/spread) (std-best-of-three parser-benchmark "measure the parser benchmark"))"#;
    let (result, oracle) = run(
        source,
        &[
            "the parser benchmark improved",
            "bananas",
            "parser benchmark holds steady",
        ],
    );
    assert_eq!(oracle.calls(), 3, "k calls, zero judging calls");
    assert_eq!(
        result.output.as_deref(),
        Some("the parser benchmark improved")
    );
    assert!(result
        .events
        .iter()
        .any(|e| matches!(e, ExecutionEvent::MediatorResolved { result: 1, .. })));
}

#[test]
fn gate_refuses_off_topic_and_or_else_prefers_the_primary() {
    let gate = r#"((# std/gate) (std-gate parser-benchmark "answer"))"#;
    let (result, _) = run(gate, &["bananas are yellow"]);
    assert_eq!(result.output, None, "off-topic answer is refused");

    let or_else = r#"((# std/gate) (std-or-else parser-benchmark "primary" "fallback"))"#;
    let (result, _) = run(
        or_else,
        &["parser benchmark first", "parser benchmark second"],
    );
    assert_eq!(
        result.output.as_deref(),
        Some("parser benchmark first"),
        "ties prefer source order"
    );
}

#[test]
fn loops_terminate_when_the_stop_macro_answers_one() {
    let source = r#"(
      (# std/loops)
      (~ step (v) '(-> ,v "improve"))
      (~ done (v) '(-> ,v "done? answer exactly 0 or 1"))
      (std-loop "seed" step done))"#;
    // Structural substitution re-executes spliced arguments: round 1 checks
    // done("seed") (2 calls, no); round 2 checks done((step "seed")) — the
    // step runs inside the check (3 calls, yes) — and the selected branch
    // re-executes (step "seed") (2 calls).
    let (result, _) = run(source, &["s1", "0", "s2", "i1", "1", "s3", "final"]);
    assert!(result
        .events
        .iter()
        .any(|e| matches!(e, ExecutionEvent::BranchSelected { .. })));
    assert!(result.diagnostics.is_empty());
}

// ── execution: strategy tier ──────────────────────────────────────

#[test]
fn evolve_keeps_the_better_candidate_deterministically() {
    let source = r#"(
      (# std/evolve)
      (~ improve (v) '(-> ,v "improve this"))
      (std-evolve tested-plan improve "write the plan"))"#;
    let (result, oracle) = run(
        source,
        &["a rough draft", "the draft", "a tested plan with stages"],
    );
    assert_eq!(oracle.calls(), 3);
    assert_eq!(result.output.as_deref(), Some("a tested plan with stages"));
}

#[test]
fn debate_and_canon_compose() {
    let source = r#"(
      (# std/debate) (# std/canon)
      (~ pro (c) '(-> ,c "defend the claim"))
      (std-debate "Pick the stronger argument" pro std-steelman "the gate holds"))"#;
    let (result, oracle) = run(source, &["c1", "defense", "c2", "opposite", "the verdict"]);
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.output.as_deref(), Some("the verdict"));
    assert_eq!(oracle.calls(), 5);
}

#[test]
fn shape_wrappers_append_their_contract() {
    let source = r#"((# std/shape) (std-one-word "name the color"))"#;
    let (_, oracle) = run(source, &["blue-ish", "blue"]);
    let prompts = oracle.prompts.borrow();
    assert!(prompts[1].starts_with("Answer with exactly one word."));
}

// ── execution: search & control tier ─────────────────────────────

#[test]
fn route_two_is_lazy_and_only_the_chosen_specialist_runs() {
    let source = r#"(
      (# std/search)
      (~ kind-a (t) '(-> ,t "is it kind A? answer exactly 0 or 1"))
      (~ a (t) '(-> ,t "handle as A"))
      (~ b (t) '(-> ,t "handle as B"))
      (std-route-two kind-a a b "the task"))"#;
    let (result, oracle) = run(source, &["t", "0", "t2", "handled by B"]);
    assert!(result.diagnostics.is_empty());
    let prompts = oracle.prompts.borrow();
    assert!(
        !prompts.iter().any(|p| p.starts_with("handle as A")),
        "unselected specialist must never fire"
    );
    assert!(prompts.iter().any(|p| p.starts_with("handle as B")));
}

#[test]
fn tournament_reexports_spread_and_runs_the_bracket() {
    let source =
        r#"((# std/tournament) (std-tournament-four quality-check "attempt the quality check"))"#;
    let (result, oracle) = run(
        source,
        &[
            "quality check attempt one",
            "off topic",
            "quality check attempt three",
            "noise",
        ],
    );
    assert_eq!(oracle.calls(), 4, "four attempts, zero judge calls");
    assert!(result.diagnostics.is_empty());
    // Three deterministic mediations: two semifinals and the final.
    let resolved = result
        .events
        .iter()
        .filter(|e| matches!(e, ExecutionEvent::MediatorResolved { .. }))
        .count();
    assert_eq!(resolved, 3);
}

#[test]
fn reflexion_retries_with_the_critique_as_input() {
    let source = r#"(
      (# std/reflexion)
      (~ worker (t) '(-> ,t "attempt the task"))
      (~ critic (a) '(-> ,a "critique the attempt"))
      (std-reflexion worker critic "the task"))"#;
    // The critic's argument is spliced syntax, so the worker executes once
    // inside the critique flow (2 calls) + critique (1) + the retry (2).
    let (result, oracle) = run(
        source,
        &["t", "attempt one", "too vague", "t", "attempt two"],
    );
    assert!(result.diagnostics.is_empty());
    let prompts = oracle.prompts.borrow();
    // The retry's task stage receives the critique as INPUT.
    let retry_task = &prompts[3];
    assert!(retry_task.starts_with("the task"));
    assert!(retry_task.contains("too vague"));
    assert_eq!(result.output.as_deref(), Some("attempt two"));
}

#[test]
fn chaired_panel_routes_the_chairs_criteria_into_every_branch() {
    let source = r#"(
      (# std/committee)
      (~ chair (t) '(-> ,t "set the judging criteria"))
      (~ p1 (t) '(-> ,t "answer as engineer"))
      (~ p2 (t) '(-> ,t "answer as operator"))
      (~ p3 (t) '(-> ,t "answer as customer"))
      (std-chaired-panel chair "Weigh the three answers" p1 p2 p3 "the question"))"#;
    let (result, oracle) = run(
        source,
        &["q", "THE CRITERIA", "q", "e", "q", "o", "q", "c", "verdict"],
    );
    assert!(result.diagnostics.is_empty());
    let prompts = oracle.prompts.borrow();
    // The criteria enter each branch at its first stage (the branch's own
    // task prompt receives the arrow's routed value as INPUT) — three
    // panelists, three deliveries beyond the chair's own firings.
    let deliveries = prompts
        .iter()
        .filter(|p| p.starts_with("the question") && p.contains("THE CRITERIA"))
        .count();
    assert_eq!(deliveries, 3, "criteria must reach every panelist branch");
    for role in [
        "answer as engineer",
        "answer as operator",
        "answer as customer",
    ] {
        assert!(
            prompts.iter().any(|p| p.starts_with(role)),
            "{role} never fired"
        );
    }
    assert_eq!(result.output.as_deref(), Some("verdict"));
}

// ── execution: the restart, sieve, mirror, and seam tiers ─────────

#[test]
fn spiral_accepts_the_first_rung_and_never_draws_the_next() {
    let source = r#"(
      (# std/spiral)
      (~ frame (budget) ($ budget))
      (~ work (directive) directive)
      (~ distil (attempt) '(-> ,attempt "distil"))
      (~ gate (attempt) '(-> ,attempt "judge"))
      (std-spiral frame distil work gate "opening" "aaa" "bbbbb"))"#;
    let (result, oracle) = run(source, &["c1", "d1", "1", "c2", "d2"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // The attempt is drawn ONCE and bound, so the rung the gate judged is the
    // rung it returns: crossing + framed budget + judge = 3, where the drawing
    // was previously paid for twice.
    assert_eq!(oracle.calls(), 3);
    // `d1` and not `d2`: the rung returned is the rung the gate judged. Drawn
    // twice, the ladder accepted one attempt and handed back another.
    assert_eq!(result.output.as_deref(), Some("d1"));
    // The lunar rung never expanded: its budget never reached a prompt.
    assert!(
        !oracle.prompts.borrow().iter().any(|p| p.contains("bbbbb")),
        "an accepted rung must not expand the next one"
    );
}

#[test]
fn spiral_ladder_is_assembled_by_concatenation_with_no_model_call() {
    // std-next is the Fibonacci recurrence: the successor of two rungs is the
    // two rungs written next to each other, composed during expansion.
    let source = r#"(
      (# std/spiral)
      (~ frame (budget) ($ budget))
      (~ work (directive) directive)
      (std-draw frame work (std-next "aaa" "bbbbb") "opening"))"#;
    let (result, oracle) = run(source, &["crossing", "drawn"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 2, "the ladder itself costs nothing");
    assert!(
        oracle.prompts.borrow()[1].starts_with("aaabbbbb"),
        "rungs concatenate: {:?}",
        oracle.prompts.borrow()[1]
    );
    assert_eq!(result.output.as_deref(), Some("drawn"));
}

#[test]
fn sieve_short_circuits_and_the_later_judge_never_fires() {
    let source = r#"(
      (# std/sieve)
      (~ compiles (v) '(-> ,v "compiles?"))
      (~ tested (v) '(-> ,v "tested?"))
      (std-when-both compiles tested "patch" "ship it"))"#;
    let (result, oracle) = run(source, &["read the patch", "0"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 2, "one rejected judge, and it stops there");
    assert!(!oracle
        .prompts
        .borrow()
        .iter()
        .any(|p| p.contains("tested?")));
    assert!(!oracle
        .prompts
        .borrow()
        .iter()
        .any(|p| p.contains("ship it")));
}

#[test]
fn mirror_runs_both_orientations_and_a_symbol_judge_stays_promptless() {
    let source = r#"((# std/mirror) (std-both-ways parser-benchmark (-> "left" "right")))"#;
    let (result, oracle) = run(
        source,
        &[
            "a",
            "parser benchmark forward",
            "b",
            "parser benchmark backward",
        ],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 4, "two orientations, zero judging calls");
    // `^` swaps producer and consumer, so the second reading fires them in the
    // opposite order.
    let prompts = oracle.prompts.borrow();
    assert_eq!(prompts[0], "left");
    assert_eq!(prompts[2], "right");
    assert!(result
        .events
        .iter()
        .any(|e| matches!(e, ExecutionEvent::MediatorResolved { .. })));
}

struct FixedInlet(&'static str);

impl Inlet for FixedInlet {
    fn ask(&self, _label: Option<&str>) -> Option<rebis_lang::Received> {
        Some(rebis_lang::Received {
            text: self.0.to_string(),
            attachments: Vec::new(),
        })
    }
}

#[test]
fn seam_gate_is_decided_by_the_host_and_costs_no_model_call() {
    let source = r#"((# std/seam) (std-gated-by "the working" "accepted path" "rejected path"))"#;
    let oracle = Scripted::new(&["work done", "accepted answer"]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate_with_inlet(
        &parse(source).expect("parse"),
        &mut record,
        &oracle,
        &NoModules,
        &FixedInlet("1"),
        RuntimeLimits::default(),
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // The working fires and the accepted branch fires. The DECISION is free:
    // a port symbol yields the host value with no model call.
    assert_eq!(oracle.calls(), 2);
    assert_eq!(result.output.as_deref(), Some("accepted answer"));
    assert!(!oracle
        .prompts
        .borrow()
        .iter()
        .any(|p| p.contains("rejected path")));
}

// ── execution: geometry tier ──────────────────────────────────────

#[test]
fn geometry_circuit_returns_to_its_origin() {
    // Four firings: origin, a, b, origin again. The value of the whole is the
    // origin's SECOND reading, informed by the round trip.
    let source = r#"(
      (# std/geometry)
      (std-circuit "origin" "a" "b"))"#;
    let (result, oracle) = run(source, &["first", "crossed a", "crossed b", "returned"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 4);
    assert_eq!(
        oracle
            .prompts
            .borrow()
            .iter()
            .filter(|p| p.starts_with("origin"))
            .count(),
        2,
        "the origin is both the entry and the exit of the circuit"
    );
    assert_eq!(result.output.as_deref(), Some("returned"));
}

#[test]
fn geometry_holonomy_judges_the_origin_against_its_round_trip() {
    // Six firings, and a SYMBOL judge decides for free: origin alone, plus the
    // four-firing circuit, is five — the origin appears three times overall.
    let source = r#"(
      (# std/geometry)
      (std-holonomy preserved-claim "origin" "a" "b"))"#;
    let (result, oracle) = run(
        source,
        &["claim preserved", "one", "two", "three", "claim preserved"],
    );

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 5, "no judging call — the judge is a symbol");
    assert_eq!(
        oracle
            .prompts
            .borrow()
            .iter()
            .filter(|p| p.starts_with("origin"))
            .count(),
        3
    );
}

#[test]
fn geometry_triangle_reads_the_ring_from_every_vertex() {
    // Nine firings: three rotations of three vertices. Every vertex appears in
    // every rotation, which is what makes this an order-invariance test.
    let source = r#"(
      (# std/geometry)
      (std-triangle stable-reading "a" "b" "c"))"#;
    let (result, oracle) = run(source, &["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 9);
    for vertex in ["a", "b", "c"] {
        assert_eq!(
            oracle
                .prompts
                .borrow()
                .iter()
                .filter(|p| p.starts_with(vertex))
                .count(),
            3,
            "{vertex} should appear once per rotation"
        );
    }
}

#[test]
fn geometry_radial_delivers_the_hub_to_every_spoke() {
    let source = r#"(
      (# std/geometry)
      (std-radial agreed-risk "hub" "a" "b" "c"))"#;
    let (result, oracle) = run(source, &["the briefing", "s1", "s2", "s3"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 4, "the hub fired more than once");
    // One hub, and every spoke receives THAT hub as INPUT. Re-read per spoke,
    // the three spokes assessed three different briefings and the mediator
    // compared readings with nothing in common.
    let prompts = oracle.prompts.borrow().clone();
    for spoke in ['a', 'b', 'c'] {
        assert!(
            prompts.iter().any(|prompt| prompt.starts_with(spoke)
                && prompt.contains("INPUT")
                && prompt.contains("the briefing")),
            "spoke {spoke} did not receive the one hub: {prompts:?}"
        );
    }
}

#[test]
fn divine_geometry_vesica_keeps_both_wholes_and_both_overlaps() {
    // Four firings: each whole once, and each crossing once. The wholes are
    // bound, so the `a` standing alone as a branch is the same `a` that
    // produced the overlap — which is the only reading under which a claim
    // appearing solely in the overlap says anything about the two workings.
    let source = r#"(
      (# std/divine-geometry)
      (std-vesica shared-ground "a" "b"))"#;
    let (result, oracle) = run(source, &["1", "2", "3", "4", "5", "6"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 4);
    for circle in ["a", "b"] {
        assert_eq!(
            oracle
                .prompts
                .borrow()
                .iter()
                .filter(|p| p.starts_with(circle))
                .count(),
            2,
            "{circle} should fire once as a whole and once reading the other"
        );
    }
    // And exactly one of each pair reads the other's answer: the whole, and the
    // overlap. Three firings meant one of them was a third, unrelated reading.
    let prompts = oracle.prompts.borrow().clone();
    for circle in ["a", "b"] {
        assert_eq!(
            prompts
                .iter()
                .filter(|p| p.starts_with(circle) && p.contains("INPUT"))
                .count(),
            1,
            "{circle} did not read the other exactly once: {prompts:?}"
        );
    }
}

#[test]
fn divine_geometry_inscribe_pins_the_frame_as_the_deliverable() {
    // Backflow: the seed and the work run first, and the FRAME is the value.
    let source = r#"(
      (# std/divine-geometry)
      (std-inscribe "frame" "seed" "work"))"#;
    let (result, oracle) = run(source, &["listed", "derived", "the framed plan"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 3);
    assert_eq!(result.output.as_deref(), Some("the framed plan"));
}

#[test]
fn divine_geometry_golden_recurses_into_the_remainder_only() {
    // Two rounds: the first remainder is judged divisible, the second is not.
    // The major part of each round is finished and never revisited.
    let source = r#"(
      (# std/divine-geometry)
      (~ maj (w) '(-> ,w "major"))
      (~ min (w) '(-> ,w "minor"))
      (~ small (w) '(-> ,w "indivisible?"))
      (std-golden joined maj min "whole" small))"#;
    let (result, oracle) = run(
        source,
        &[
            "w1",
            "0", // round one: the whole is not yet indivisible
            "w2",
            "bulk", // the major part — finished, never revisited
            "w3",
            "tail",
            "1", // the remainder, judged indivisible
            "w4",
            "final tail", // so it stands as the descent's last value
        ],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert!(
        oracle
            .prompts
            .borrow()
            .iter()
            .any(|prompt| prompt.starts_with("major")),
        "the greater part is produced at least once"
    );
    assert!(
        oracle
            .prompts
            .borrow()
            .iter()
            .any(|prompt| prompt.starts_with("indivisible?")),
        "the descent is bounded by the caller's judge, not a base case"
    );
}

#[test]
fn spiral_reexports_the_fibonacci_recurrence_from_divine_geometry() {
    // `std-next` is defined in std/divine-geometry, beside the proportion its
    // ratios converge on. std/spiral re-exports it, so a caller that imports
    // only the ladder still gets the recurrence — and gets it from one place.
    let ladder = r"((# std/spiral) (std-next eight thirteen))";
    let (result, oracle) = run(ladder, &["twenty-one"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        oracle.calls(),
        1,
        "the recurrence is assembled by `$` during expansion; the single call \
         is the composed rung firing in prompt position"
    );
    assert_eq!(oracle.prompts.borrow()[0], "eightthirteen");

    // Importing the defining module directly gets the same macro.
    let direct = r"((# std/divine-geometry) (std-next eight thirteen))";
    let (result, oracle) = run(direct, &["twenty-one"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.prompts.borrow()[0], "eightthirteen");
}

// ── documentation discipline ──────────────────────────────────────

#[test]
fn every_macro_documents_its_cost() {
    // Design rule 4: structural substitution re-executes a spliced argument
    // wherever it appears, so a caller cannot infer spend from a signature.
    // Every macro therefore states its cost at the definition. Enforced here
    // because a rule that lives only in prose is a rule that rots.
    for (name, source) in std_modules() {
        let declarations = declaration_lines(source);
        let mut comment = String::new();
        for (index, line) in source.lines().enumerate() {
            // A declaration documents the macro below it; it must not
            // clear the comment block that documents the same macro.
            if declarations.contains(&index) {
                continue;
            }
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix(';') {
                comment.push_str(rest);
                comment.push('\n');
            } else if let Some(rest) = trimmed.strip_prefix("(~ ") {
                let macro_name = rest.split_whitespace().next().unwrap_or(rest);
                assert!(
                    comment.contains("Cost:"),
                    "{name}: {macro_name} has no `; Cost:` note (design rule 4)"
                );
                comment.clear();
            } else if !trimmed.is_empty() {
                comment.clear();
            }
        }
    }
}

#[test]
fn every_macro_documents_each_of_its_parameters() {
    // The parameter contract is the interface: what shape an argument must
    // have, and how often it fires. Every parameter is named in the comment
    // block above its definition.
    for (name, source) in std_modules() {
        let declarations = declaration_lines(source);
        let mut comment = String::new();
        for (index, line) in source.lines().enumerate() {
            if declarations.contains(&index) {
                continue;
            }
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix(';') {
                comment.push_str(rest);
                comment.push('\n');
            } else if let Some(rest) = trimmed.strip_prefix("(~ ") {
                let mut parts = rest.splitn(2, '(');
                let macro_name = parts.next().unwrap_or("").trim();
                let params = parts
                    .next()
                    .and_then(|tail| tail.split(')').next())
                    .unwrap_or("");
                for parameter in params.split_whitespace() {
                    assert!(
                        comment.contains(parameter),
                        "{name}: {macro_name} does not document its `{parameter}` parameter"
                    );
                }
                comment.clear();
            } else if !trimmed.is_empty() {
                comment.clear();
            }
        }
    }
}

struct NoModules;

impl ModuleResolver for NoModules {
    fn resolve(&self, _module: &ModuleName) -> Result<Option<String>, String> {
        Ok(None)
    }
}

// ── std/memory: flashbacks ────────────────────────────────────────

// Every working here INTERPOLATES its argument rather than firing it, so each
// macro's firing count is the macro's own and nothing leaks in from the fixture.
const WORKINGS: &str = r#"
  (~ work (topic) '($ "Work on: " ,topic))
  (~ note (topic) '($ "Report one finding about: " ,topic))
  (~ fix (topic) '($ "Propose a fix for: " ,topic))
  (~ first (topic) '($ "Reproduce: " ,topic))
  (~ second (topic) '($ "Diagnose: " ,topic))
  (~ third (topic) '($ "Repair: " ,topic))
"#;

fn run_memory(source: &str, answers: &[&str]) -> (Orchestration, Scripted) {
    run(&format!("((# std/memory){WORKINGS}{source})"), answers)
}

#[test]
fn std_informed_hands_a_stage_what_the_run_already_found() {
    // The first stage establishes a fact; std-informed's stage then receives
    // that fact as input, with nothing re-derived and no extra call.
    let (result, oracle) = run_memory(
        r#"(-> (note "the retry queue") (std-informed "the retry queue" fix))"#,
        &[
            "The retry queue drops every message after the third redelivery.",
            "Cap redeliveries and dead-letter the rest.",
        ],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let prompts = oracle.prompts.borrow();
    assert_eq!(prompts.len(), 2, "one firing per stage: {prompts:?}");
    assert!(
        prompts[1].contains("Propose a fix") && prompts[1].contains("redelivery"),
        "the stage was not informed by memory: {:?}",
        prompts[1]
    );
}

#[test]
fn a_recall_reads_the_record_at_the_moment_its_stage_runs() {
    // Two identical recalls, one program. The second must see what the stage
    // between them added — recall is evaluated where it SITS, not where it was
    // written, which is what makes memory accumulate during a run.
    let (result, oracle) = run_memory(
        r#"(-> (std-grounded "the queue" note) (std-grounded "the queue" note))"#,
        &["The queue stalls under load.", "The queue loses ordering."],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let prompts = oracle.prompts.borrow();
    assert_eq!(prompts.len(), 2, "one firing per stage: {prompts:?}");
    assert!(
        !prompts[0].contains("stalls"),
        "the first stage recalled a fact that did not exist yet: {:?}",
        prompts[0]
    );
    assert!(
        prompts[1].contains("stalls"),
        "the second stage did not see the first stage's finding: {:?}",
        prompts[1]
    );
}

#[test]
fn std_recalled_branches_on_whether_there_is_memory_at_all() {
    // Empty record: the gate reads an empty recall, answers 0, and only the
    // `forgotten` branch expands.
    let (result, oracle) = run_memory(
        r#"(std-recalled "a subject never mentioned" "recall it" "establish it")"#,
        &["0", "established"],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let prompts = oracle.prompts.borrow();
    assert_eq!(prompts.len(), 2, "gate plus one branch: {prompts:?}");
    assert!(prompts[1].contains("establish it"), "{:?}", prompts[1]);
    assert!(
        !prompts.iter().any(|prompt| prompt.contains("recall it")),
        "the remembered branch ran anyway: {prompts:?}"
    );
}

#[test]
fn every_memory_macro_costs_exactly_what_it_documents() {
    // The cost notes in std/memory are the module's interface. A flashback and
    // a preface are both free, so these counts are the workings alone.
    for (source, calls) in [
        (r#"(std-recall "a topic")"#, 0),
        (r#"(std-informed "a topic" work)"#, 1),
        (r#"(std-grounded "a topic" work)"#, 1),
        (r#"(std-continuity "a topic" work)"#, 2),
        (r#"(std-arc "a topic" first second third)"#, 3),
    ] {
        let (result, oracle) = run_memory(source, &["a", "b", "c", "d", "e"]);
        assert!(
            result.diagnostics.is_empty(),
            "{source}: {:?}",
            result.diagnostics
        );
        assert_eq!(
            oracle.calls(),
            calls,
            "{source} fired the wrong number of times"
        );
    }
}

#[test]
fn std_keep_if_keeps_the_finding_its_judge_actually_saw() {
    // The shape the binding made possible. Without it, judging `(work topic)`
    // and then keeping `(work topic)` fires the work twice — so the judge
    // approves one answer and the store keeps another, and nothing in the
    // program says so.
    let (result, oracle) = run(
        r#"((# std/memory) (std-keep-if the-queue diagnose std-binary))
           (~ diagnose (topic) "diagnose it")"#,
        &["the retries never back off", "1"],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 2, "the work fired more than once");
    assert_eq!(
        result.kept,
        vec!["the retries never back off".to_string()],
        "the kept finding is not the one that was judged"
    );
    assert_eq!(result.output.as_deref(), Some("the retries never back off"));
}

#[test]
fn std_keep_if_forgets_what_its_judge_refuses() {
    let (result, _) = run(
        r#"((# std/memory) (std-keep-if the-queue diagnose std-binary))
           (~ diagnose (topic) "diagnose it")"#,
        &["a vague restatement", "0"],
    );
    assert!(result.kept.is_empty(), "a refused finding was kept");
    // Refused, not lost: the answer is still this run's, it simply does not
    // outlive it.
    assert_eq!(result.output.as_deref(), Some("a vague restatement"));
}

#[test]
fn a_loop_fires_its_step_once_per_round() {
    // std-loop used to splice the step into the stop check AND the
    // continuation, so a model — not being a function — answered differently in
    // each, and the round count multiplied the firings.
    let (result, oracle) = run(
        r#"((# std/loops) (std-loop draft tighten done))
           (~ tighten (v) "tighten it")
           (~ done (v) "is it done")"#,
        &["0", "tighter", "0", "tighter still", "1"],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // Two rounds: stop, step, stop, step, stop. Five calls, not eight.
    assert_eq!(oracle.calls(), 5, "the step fired more than once a round");
    assert_eq!(
        result.output.as_deref(),
        Some("tighter still"),
        "the loop returned a value no stop rule ever saw"
    );
}

// ── correspondence ────────────────────────────────────────────────

#[test]
fn correspondence_share_shows_one_answer_to_every_reader() {
    let source = r#"(
      (# std/correspondence)
      (~ one (v) ($ "one:" v))
      (~ two (v) ($ "two:" v))
      (~ three (v) ($ "three:" v))
      (std-share agreed one two three "derive it"))"#;
    let (result, oracle) = run(source, &["THE ANSWER", "a", "b", "c"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // Four calls, not six: the subject fires once and each reader once.
    assert_eq!(oracle.calls(), 4, "the subject was derived more than once");
    let prompts = oracle.prompts.borrow().clone();
    for reader in ["one:", "two:", "three:"] {
        assert!(
            prompts
                .iter()
                .any(|prompt| prompt == &format!("{reader}THE ANSWER")),
            "{reader} did not read the one answer: {prompts:?}"
        );
    }
}

#[test]
fn correspondence_memo_pays_on_a_miss_and_not_on_a_hit() {
    // A miss: nothing is remembered, so the judge says so, the work runs, and
    // its answer is marked to outlive the run.
    let source = r#"(
      (# std/correspondence)
      (~ diagnose (topic) "diagnose it")
      (std-memo the-queue diagnose))"#;
    let (miss, oracle) = run(source, &["0", "the retries never back off"]);
    // A miss reports itself: recall answered nothing, and the binding says so.
    // That is information rather than a failure — it is exactly the condition
    // the macro then acts on.
    assert!(
        miss.diagnostics
            .iter()
            .all(|d| matches!(d, RuntimeDiagnostic::UnboundValue { .. })),
        "{:?}",
        miss.diagnostics
    );
    assert_eq!(
        oracle.calls(),
        2,
        "a miss should cost the judge and the work"
    );
    assert_eq!(
        miss.kept,
        vec!["the retries never back off".to_string()],
        "a computed answer was not kept for the next run"
    );

    // A hit: the record already holds the topic, the judge accepts it, and the
    // work never fires. Nothing new is kept — it was already known.
    let oracle = Scripted::new(&["1"]);
    let mut record = Record::from_texts(&["the retry queue never backs off"]);
    let hit = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(hit.diagnostics.is_empty(), "{:?}", hit.diagnostics);
    assert_eq!(oracle.calls(), 1, "the work fired on a hit");
    assert!(hit.kept.is_empty(), "a recalled answer was kept again");
    assert!(
        hit.output
            .as_deref()
            .is_some_and(|answer| answer.contains("backs off")),
        "the hit did not answer with what was remembered: {:?}",
        hit.output
    );
}

#[test]
fn correspondence_settled_stops_when_the_record_stops_moving() {
    // The loop carries no state: each round's answer enters the record, and
    // the comparator reads the topic before and after. Two rounds, then the
    // comparator agrees.
    let source = r#"(
      (# std/correspondence)
      (~ investigate (topic) "look again")
      (~ same (before after) "unchanged?")
      (std-settled the-migration investigate same))"#;
    let (result, oracle) = run(source, &["first finding", "0", "second finding", "1"]);
    // The first reading of a topic nobody has written about is empty, and the
    // binding reports it. That is the loop's normal starting condition, not a
    // fault: it is what the comparator is given to notice a change against.
    assert!(
        result
            .diagnostics
            .iter()
            .all(|d| matches!(d, RuntimeDiagnostic::UnboundValue { .. })),
        "{:?}",
        result.diagnostics
    );
    assert_eq!(oracle.calls(), 4, "one work and one comparator per round");
    assert_eq!(result.output.as_deref(), Some("second finding"));
}

#[test]
fn correspondence_through_lets_the_caller_stand_between_rounds() {
    // Open iteration: the wrap sees every round's result and its answer is what
    // the next round receives, so a caller can curate, strip, or record without
    // writing another loop and another termination argument.
    let source = r#"(
      (# std/correspondence)
      (~ tighten (v) "tighten")
      (~ done (v) "finished?")
      (~ note (v) ($ "kept:" v))
      (std-through note tighten done "draft"))"#;
    let (result, oracle) = run(
        source,
        &[
            "0",
            "round one",
            "carried one",
            "0",
            "round two",
            "carried two",
            "1",
        ],
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let prompts = oracle.prompts.borrow().clone();
    assert!(
        prompts.iter().any(|prompt| prompt == "kept:round one"),
        "the wrap did not see the round's result: {prompts:?}"
    );
    // And what the wrap answered is what the next round carried.
    assert_eq!(result.output.as_deref(), Some("carried two"));
}

#[test]
fn correspondence_corresponds_measures_what_memory_changed() {
    // The same working run knowing only its subject, and again knowing what the
    // project recorded about it. The mediation is the distance between them.
    let source = r#"(
      (# std/correspondence)
      (~ diagnose (topic) (-> topic "diagnose it"))
      (std-corresponds unchanged-by-memory the-queue diagnose))"#;
    let mut record = Record::from_texts(&["the retry queue never backs off"]);
    let oracle = Scripted::new(&[
        "bare topic",
        "bare reading",
        "grounded",
        "remembered reading",
    ]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // One reading saw the record and the other did not — which is the whole
    // measurement.
    let prompts = oracle.prompts.borrow().clone();
    assert!(
        prompts.iter().any(|prompt| prompt.contains("backs off")),
        "the grounded reading never saw the record: {prompts:?}"
    );
    assert!(
        prompts.iter().any(|prompt| !prompt.contains("backs off")),
        "the bare reading was not bare: {prompts:?}"
    );
}

struct FileInlet;
impl Inlet for FileInlet {
    fn ask(&self, label: Option<&str>) -> Option<rebis_lang::Received> {
        Some(rebis_lang::Received {
            text: format!("delivered for {}", label.unwrap_or("nothing")),
            attachments: Vec::new(),
        })
    }
    fn load(&self, source: &str) -> Option<rebis_lang::Received> {
        (source == "./CONTEXT.md").then(|| rebis_lang::Received {
            text: "This project is a payments service.".to_string(),
            attachments: Vec::new(),
        })
    }
}

#[test]
fn seam_reading_hands_a_named_source_to_a_working() {
    let source = r#"(
      (# std/seam)
      (~ diagnose (v) (-> v "what does this say"))
      (std-reading ./CONTEXT.md diagnose))"#;
    let oracle = Scripted::new(&["a reading"]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate_with_inlet(
        &parse(source).expect("parse"),
        &mut record,
        &oracle,
        &NoModules,
        &FileInlet,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // One firing: reading costs nothing, and the file's text arrived as INPUT.
    assert_eq!(oracle.calls(), 1);
    assert!(
        oracle.prompts.borrow()[0].contains("payments service"),
        "the source never reached the working: {:?}",
        oracle.prompts.borrow()
    );
}

#[test]
fn seam_framing_puts_a_source_in_front_of_every_prompt_inside() {
    let source = r#"(
      (# std/seam)
      (std-framed-by ./CONTEXT.md ("audit security" "audit cost")))"#;
    let oracle = Scripted::new(&["one", "two"]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate_with_inlet(
        &parse(source).expect("parse"),
        &mut record,
        &oracle,
        &NoModules,
        &FileInlet,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let prompts = oracle.prompts.borrow().clone();
    assert_eq!(prompts.len(), 2, "framing fired a model of its own");
    for prompt in &prompts {
        assert!(
            prompt.starts_with("This project is a payments service."),
            "framing is not in front: {prompt:?}"
        );
    }
    // And the prompt's own words survive, after the framing.
    assert!(prompts[0].contains("audit security"));
}

#[test]
fn a_program_that_reads_a_file_does_not_require_one() {
    // `Inlet::load` defaults to nothing, so a host grants file access by
    // writing the method. Under one that does not, the read is diagnosed and
    // the working still runs — reading a file is not requiring one.
    let source = r#"(
      (# std/seam)
      (~ diagnose (v) (-> v "what does this say"))
      (std-reading ./CONTEXT.md diagnose))"#;
    let (result, oracle) = run(source, &["a reading"]);
    assert!(result
        .diagnostics
        .iter()
        .any(|d| matches!(d, RuntimeDiagnostic::InputUnavailable { .. })));
    assert_eq!(oracle.calls(), 1, "the working did not run");
}

// ── std/imaginary: the plane, and what it is for ──────────────────

/// The module's whole thesis in one call: explore, learn, retry knowing, and
/// remember only the result.
///
/// Three firings, one line of evidence. Without the plane the second attempt
/// could not have been told anything — the record that would have carried the
/// lesson is exactly the record the first space discarded — and without the
/// space the record would hold the failed attempt and the lesson as well as the
/// answer, both phrased in the answer's own vocabulary and both competing with
/// it at every later recall.
#[test]
fn std_explored_learns_from_an_attempt_it_does_not_remember() {
    let source = r#"((# std/imaginary)
                      (~ attempt () "Try the migration.")
                      (~ what-went-wrong (a) (-> a "What failed?"))
                      (std-explored migration (attempt) what-went-wrong))"#;
    let oracle = Scripted::new(&[
        "tried the naive copy",
        "LESSON: the naive copy deadlocks on the migration",
        "final answer",
    ]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 3, "the attempt, the lesson, the retry");
    assert!(
        oracle
            .prompts()
            .iter()
            .any(|prompt| prompt.contains("LESSON")),
        "the second attempt was not told what the first learned: {:?}",
        oracle.prompts()
    );
    assert_eq!(
        record.len(),
        1,
        "only the result is evidence — the attempt and the lesson are not"
    );
    assert_eq!(result.output.as_deref(), Some("final answer"));
    assert!(
        result.kept.is_empty(),
        "a plane mark must not reach the run"
    );
}

/// std-noted is the primitive the rest are built from: it learns and leaves
/// the record untouched.
#[test]
fn std_noted_marks_the_plane_and_leaves_no_evidence() {
    let source = r#"((# std/imaginary) (std-noted "Find out.") "Now answer.")"#;
    let oracle = Scripted::new(&["a dead end", "the answer"]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 2);
    assert_eq!(record.len(), 1, "the note is not evidence");
    assert_eq!(record.raw(0), Some("the answer"));
}

// ── std/source: a program about itself ──────────────────────────────

/// Whole-program iteration, which no macro could express.
///
/// Every loop the library had before `@` was a macro calling itself — a named
/// PIECE of a program, re-expanded. `std-until` re-enters the program entire,
/// so the setup outside the loop runs again on each pass too. That is the
/// difference being asserted here: three passes, and the prelude fires on all
/// three, which a macro-recursive loop could never have done.
#[test]
fn std_until_re_enters_the_whole_program() {
    let source = r#"((# std/source)
                      (~ done (v) (-> v "Finished? Answer exactly 0 or 1."))
                      "prelude"
                      (std-until done "attempt"))"#;
    // Two passes rejected, the third accepted.
    let oracle = Scripted::new(&[
        "prelude one",
        "first try",
        "0",
        "prelude two",
        "second try",
        "0",
        "prelude three",
        "third try",
        "1",
    ]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let preludes = oracle
        .prompts()
        .iter()
        .filter(|prompt| prompt.contains("prelude"))
        .count();
    assert_eq!(
        preludes,
        3,
        "the whole program should re-enter, prelude included: {:?}",
        oracle.prompts()
    );
    assert_eq!(oracle.calls(), 9, "three passes of three calls");
    assert_eq!(result.output.as_deref(), Some("third try"));
}

/// The base case a re-entering program needs — and it asks the RECORD.
///
/// An earlier version gated on `<>`, which is the same text on every pass and
/// so cannot tell one from another; worse, a judge that put its argument in an
/// executable position re-entered the whole program. What differs between
/// passes is what the run has learned.
#[test]
fn std_first_pass_runs_its_body_only_while_the_topic_is_unknown() {
    let source = r#"((# std/source)
                      (std-first-pass beacon "Establish the beacon."))"#;
    // Nothing recalled yet, so the gate is not even asked: the body runs.
    let oracle = Scripted::new(&["0", "the beacon is green"]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.output.as_deref(), Some("the beacon is green"));

    // With the topic already in the record, the gate accepts and the body is
    // silent — the setup does not run a second time.
    let oracle = Scripted::new(&["1"]);
    let mut record = Record::from_texts(&["the beacon is green"]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 1, "only the gate fired");
    assert!(result.output.is_none(), "the skipped body answers nothing");
}

/// Reading the program costs nothing and reaches the worker as text.
#[test]
fn std_reflected_hands_the_program_to_a_worker() {
    let source = r#"((# std/source)
                      (~ explain (p) ($ "Explain: " p))
                      (std-reflected explain))"#;
    let oracle = Scripted::new(&["an explanation"]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 1, "reading the program is free");
    assert!(
        oracle.prompts()[0].contains("std-reflected"),
        "the worker got the program: {:?}",
        oracle.prompts()[0]
    );
}

// ── std/meta: a program that writes a program ─────────────────────

/// The generation loop, and the property that makes it a ratchet.
///
/// Each attempt writes a program and runs it inside a space, so a rejected
/// attempt leaves no evidence — and marks what it produced to the plane, so the
/// next attempt can read it. Three attempts, and the record ends holding only
/// what the accepted one answered.
#[test]
fn std_rewritten_retries_without_remembering_the_attempts() {
    let source = r#"((# std/meta)
                      (~ it-worked (v) (-> v "Good enough? Answer exactly 0 or 1."))
                      (std-rewritten it-worked "Write a program."))"#;
    let oracle = Scripted::new(&[
        r#"("an intermediate step" "attempt one")"#,
        "intermediate",
        "PHLOGISTON was wrong",
        "0",
        r#"("an intermediate step" "attempt two")"#,
        "intermediate",
        "COBALT was wrong",
        "0",
        r#"("an intermediate step" "attempt three")"#,
        "intermediate",
        "the good answer",
        "1",
    ]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        oracle.calls(),
        12,
        "three attempts of write, two steps, gate"
    );
    assert_eq!(result.output.as_deref(), Some("the good answer"));
    assert!(result.kept.is_empty(), "nothing outlived the run");
    // Each attempt's ANSWER is evidence — a verdict has to be passed on
    // something — but its WORKING is not: the step the generated program took
    // before answering stayed inside the space.
    assert!(
        record.recall("intermediate", 8, 512).is_empty(),
        "a generated program's working leaked out of its space"
    );

    // The ratchet: attempt two was told what attempt one produced.
    let prompts = oracle.prompts();
    let gate_two = prompts
        .iter()
        .filter(|prompt| prompt.contains("Good enough?"))
        .nth(1)
        .expect("a second gate fired");
    assert!(
        gate_two.contains("COBALT"),
        "the gate judged the attempt it was given: {gate_two:?}"
    );
}

/// The containment `std-drafted` exists for.
#[test]
fn std_drafted_keeps_a_generated_program_s_working_out_of_the_record() {
    let source = r#"((# std/meta)
                      (std-drafted "Write a program.")
                      "the real work")"#;
    let oracle = Scripted::new(&[
        r#"("PHLOGISTON step" "the drafted answer")"#,
        "phlogiston working",
        "the drafted answer",
        "the real answer",
    ]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert!(
        record.recall("phlogiston", 8, 512).is_empty(),
        "the generated program's intermediate step became evidence"
    );
    assert_eq!(result.output.as_deref(), Some("the real answer"));
}

// ── std/amend: changing your mind ─────────────────────────────────

/// The pairing the module exists for: a chain checked at every arrow, and its
/// result recorded as the belief on the subject.
///
/// And the correct failure — a broken chain answers nothing, a `nothing` buries
/// nothing, so the old belief survives rather than being replaced by a result
/// whose derivation was refused.
#[test]
fn std_amended_replaces_a_belief_only_when_the_chain_held() {
    let source = r#"((# std/amend)
                      "The route goes through the cache."
                      (std-amended the-route "Held? Answer exactly 0 or 1."
                        (-> "reconsider" "conclude")))"#;

    // The chain holds: the new belief replaces the old.
    // Order: the first belief, the producer, the consumer, then the check —
    // an invariant fires AFTER the stage it is judging.
    let oracle = Scripted::new(&[
        "The route goes through the cache.",
        "reconsidered",
        "The route goes through the index.",
        "1",
    ]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let recalled = record.recall("route", 8, 1597).text(&record);
    assert!(recalled.contains("index"), "{recalled}");
    assert!(
        !recalled.contains("cache"),
        "the old belief survived: {recalled}"
    );

    // The chain is refused: nothing is buried, and the old belief stands.
    let oracle = Scripted::new(&[
        "The route goes through the cache.",
        "reconsidered",
        "The route goes through the index.",
        "0",
    ]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    let recalled = record.recall("route", 8, 1597).text(&record);
    assert!(
        recalled.contains("cache"),
        "a refused chain must leave the old belief standing: {recalled}"
    );
    assert!(result.output.is_none(), "and answer nothing");
}

/// The guard: `*` is the one mistake a run cannot undo, so a gate before it is
/// cheap by comparison.
#[test]
fn std_corrected_if_buries_nothing_when_its_judge_refuses() {
    let source = r#"((# std/amend)
                      "The parser is broken."
                      (std-corrected-if better parser "Look again.")
                      (~ better (v) (-> v "Better? Answer exactly 0 or 1.")))"#;
    let oracle = Scripted::new(&["The parser is broken.", "The parser is broken.", "0"]);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        record.len(),
        3,
        "a refused correction buries nothing, so every line is still reachable"
    );
}

// ── std/context: the record as a budget ───────────────────────────
//
// Every assertion here is about what became EVIDENCE, not about what ran. The
// module's whole claim is that a firing can happen without its answer costing
// something at every later recall, so each test runs work whose answer is
// deliberately distinctive and then asks the record whether it can be found.

struct ScoreInlet;
impl Inlet for ScoreInlet {
    fn ask(&self, _label: Option<&str>) -> Option<rebis_lang::Received> {
        None
    }
    fn load(&self, source: &str) -> Option<rebis_lang::Received> {
        (source == "state/score/sharpe").then(|| rebis_lang::Received {
            text: "17823/10000".to_string(),
            attachments: Vec::new(),
        })
    }
}

fn with_inlet(source: &str, answers: &[&str]) -> (Orchestration, Scripted, Record) {
    let oracle = Scripted::new(answers);
    let mut record = Record::from_texts::<&str>(&[]);
    let result = orchestrate_with_inlet(
        &parse(source).expect("parse"),
        &mut record,
        &oracle,
        &NoModules,
        &ScoreInlet,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    (result, oracle, record)
}

#[test]
fn performed_runs_the_work_and_leaves_the_receipt_out_of_the_record() {
    let source = r#"((# std/context) (std-performed "write the checkpoint"))"#;
    let (result, oracle, record) = with_inlet(source, &["phlogiston exit status 0"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // The work happened.
    assert_eq!(oracle.calls(), 1);
    // What crossed out is the free acknowledgement, which `%` can read.
    assert_eq!(result.output.as_deref(), Some("1"));
    // And the receipt is not evidence, so no later recall pays for it.
    assert!(
        record.recall("phlogiston", 8, 1597).is_empty(),
        "the receipt became evidence"
    );
}

#[test]
fn obtained_crosses_the_exact_value_and_not_the_sentence_about_it() {
    let source = r#"((# std/context)
                     (std-obtained "run the measurement" state/score/sharpe))"#;
    let (result, oracle, record) = with_inlet(source, &["phlogiston: the sharpe was about 1.8"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.calls(), 1, "the obtain is free");
    // The value itself, exactly, in a form the numeric plane can read.
    assert_eq!(result.output.as_deref(), Some("17823/10000"));
    assert!(
        record.recall("phlogiston", 8, 1597).is_empty(),
        "the paraphrase became evidence alongside the value"
    );
}

#[test]
fn an_obtained_measurement_is_comparable_for_free() {
    // The reason the ratio form matters: a decimal cannot enter the numeric
    // plane at all, so a measurement that arrives as prose cannot be compared
    // without spending a call on a model to do arithmetic.
    let source = r#"((# std/context)
                     (= s (std-obtained "measure" state/score/sharpe)
                        |([more] s 1/2)|))"#;
    let (result, oracle, _) = with_inlet(source, &["a receipt"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.output.as_deref(), Some("1"));
    assert_eq!(oracle.calls(), 1, "only the measurement fired");
}

#[test]
fn forgotten_leaves_nothing_at_all() {
    let source = r#"((# std/context) (std-forgotten "rotate the logs"))"#;
    let (result, oracle, record) = with_inlet(source, &["phlogiston rotated four files"]);
    assert_eq!(oracle.calls(), 1, "the work still runs");
    assert_eq!(result.output.as_deref(), None, "nothing crosses out");
    assert!(record.recall("phlogiston", 8, 1597).is_empty());
    assert!(result.kept.is_empty(), "not even plane memory");
}

#[test]
fn once_pays_for_a_finding_the_first_time_and_recalls_it_afterwards() {
    let source = r#"((# std/context)
                     (~ diagnose (t) (-> t "establish it"))
                     (std-once the-retry-queue diagnose))"#;
    // Nothing known: the gate answers 1 for substantive... so seed the record.
    let oracle = Scripted::new(&["1", "should not fire"]);
    let mut record = Record::from_texts(&["the retry queue drops messages on restart"]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // One firing: the gate. The work was never needed.
    assert_eq!(
        oracle.calls(),
        1,
        "the work fired despite the memory: {:?}",
        oracle.prompts()
    );
    assert!(result.output.unwrap_or_default().contains("retry queue"));
}

#[test]
fn once_does_the_work_when_nothing_is_known_and_keeps_it() {
    let source = r#"((# std/context)
                     (~ diagnose (t) (-> t "establish it"))
                     (std-once the-retry-queue diagnose))"#;
    // An empty record: the gate answers 0, so the work runs and is dreamed.
    let (result, oracle) = run(source, &["0", "the queue drops on restart"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // Two: the gate, then the working. `(-> t "establish it")` is one firing —
    // a symbol is not a firing form, so only the prompt fires.
    assert_eq!(oracle.calls(), 2, "gate then work: {:?}", oracle.prompts());
    assert_eq!(
        result.kept,
        vec!["the queue drops on restart".to_string()],
        "a finding paid for once must outlive the run"
    );
}

#[test]
fn compacted_replaces_a_subject_with_one_line_and_buries_the_rest() {
    let source = "((# std/context) (std-compacted the-retry-queue))";
    let oracle = Scripted::new(&["the queue drops on restart; overturned by a clean failover"]);
    let mut record = Record::from_texts(&[
        "the retry queue was investigated",
        "the retry queue might be fine",
        "the retry queue drops messages on restart",
    ]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // One firing to reduce; the recall, the supersede and the dream are free.
    assert_eq!(oracle.calls(), 1);
    // The reduction saw the accumulated lines.
    assert!(
        oracle.prompts()[0].contains("might be fine"),
        "the reduction never read the memory: {:?}",
        oracle.prompts()
    );
    // It outlives the run, which is what makes compaction worth doing.
    assert_eq!(result.kept.len(), 1);
    // And the superseded belief is no longer reachable.
    let left = record.recall("the retry queue", 8, 1597).text(&record);
    assert!(
        !left.contains("might be fine"),
        "the old belief survived the supersede: {left}"
    );
}

#[test]
fn narrowed_reduces_what_reaches_one_working_without_touching_memory() {
    let source = r#"((# std/context)
                     (~ repair (v) (-> v "fix it"))
                     (std-narrowed the-retry-queue does-it-drop-on-restart repair))"#;
    let oracle = Scripted::new(&["it drops on restart", "a fix"]);
    let mut record = Record::from_texts(&[
        "the retry queue drops messages on restart",
        "the retry queue has an unrelated metrics label bug",
    ]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        oracle.calls(),
        2,
        "the narrowing and the working: {:?}",
        oracle.prompts()
    );
    // The working received the extract, not the whole subject.
    assert!(oracle.prompts()[1].contains("drops on restart"));
    assert!(
        !oracle.prompts()[1].contains("metrics label"),
        "the narrowing did not narrow: {:?}",
        oracle.prompts()[1]
    );
    // Memory is untouched: both original lines are still reachable.
    let still = record.recall("the retry queue", 8, 1597).text(&record);
    assert!(
        still.contains("metrics label"),
        "narrowing must not change the record: {still}"
    );
}

#[test]
fn narrowed_two_isolates_each_subject_to_the_question_before_the_working_sees_either() {
    let source = r#"((# std/context)
                     (~ repair (a b) (+ a (+ b "fix it")))
                     (std-narrowed-two the-retry-queue the-interface
                       does-it-drop-on-restart repair))"#;
    let oracle = Scripted::new(&["it drops on restart", "must ack within 2s", "a fix"]);
    let mut record = Record::from_texts(&[
        "the retry queue drops messages on restart",
        "the retry queue has an unrelated metrics label bug",
        "the interface must ack within 2s",
        "the interface uses protobuf",
    ]);
    let result = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        oracle.calls(),
        3,
        "one narrowing per subject, then the working: {:?}",
        oracle.prompts()
    );
    // Each narrowing saw only its own subject's memory.
    assert!(oracle.prompts()[0].contains("drops messages on restart"));
    assert!(!oracle.prompts()[0].contains("ack within 2s"));
    assert!(oracle.prompts()[1].contains("ack within 2s"));
    assert!(!oracle.prompts()[1].contains("drops messages on restart"));
    // The working received both extracts, neither the unrelated detail.
    assert!(oracle.prompts()[2].contains("drops on restart"));
    assert!(oracle.prompts()[2].contains("ack within 2s"));
    assert!(!oracle.prompts()[2].contains("metrics label"));
    assert!(!oracle.prompts()[2].contains("protobuf"));
    // Memory is untouched.
    let queue = record.recall("the retry queue", 8, 1597).text(&record);
    assert!(queue.contains("metrics label"));
    let iface = record.recall("the interface", 8, 1597).text(&record);
    assert!(iface.contains("protobuf"));
}

#[test]
fn every_context_macro_is_free_except_the_ones_that_judge() {
    // The module's cost claim, checked rather than asserted in a comment:
    // spaces, dreams, flashbacks, supersedes and quantities add no model call.
    let (_, oracle) = run(
        r#"((# std/context) (std-performed "a") (std-forgotten "b"))"#,
        &["one", "two"],
    );
    assert_eq!(oracle.calls(), 2, "two workings, two calls, no overhead");
}

// ── std/parallel ──────────────────────────────────────────────────
//
// The module names shapes the square already permits, so every test here is
// really two claims: the expansion fires what the `; Cost:` note says it
// fires, and the answers arrive where the prose says they arrive.

/// A worker that costs exactly one firing, so a cost note can be read off the
/// call count without arithmetic about the worker's own internals.
const ONCE: &str = r"(~ once (x) ',x)";

#[test]
fn parallel_paired_runs_each_worker_on_its_own_input() {
    let source = format!(
        r#"(
          (# std/parallel)
          {ONCE}
          (~ twice-over (x) '(-> ,x "again"))
          (std-paired gathered once "alpha" twice-over "beta"))"#
    );
    let (result, oracle) = run(&source, &["a", "b", "b2"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // One firing for `once`, two for `twice-over`, and nothing for the symbol
    // merge: each worker sees its own input and no other.
    assert_eq!(oracle.calls(), 3);
    let prompts = oracle.prompts();
    assert!(prompts[0].starts_with("alpha"));
    assert!(prompts[1].starts_with("beta"));
    assert!(
        !prompts[1].contains('a'.to_string().as_str()) || !prompts[1].contains("INPUT"),
        "the two pairs must not see each other: {prompts:?}"
    );
}

#[test]
fn parallel_in_stages_holds_the_second_phase_until_the_first_has_merged() {
    let source = r#"(
      (# std/parallel)
      (std-in-stages "chair" "alpha" "beta" "gamma" "delta"))"#;
    let (result, oracle) = run(source, &["a", "b", "merged-one", "c", "d", "merged-two"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // Four branches and TWO mediations — the merge is spliced once per phase.
    assert_eq!(oracle.calls(), 6);
    let prompts = oracle.prompts();
    let chairs: Vec<&String> = prompts.iter().filter(|p| p.starts_with("chair")).collect();
    assert_eq!(chairs.len(), 2, "one mediation per phase: {prompts:?}");
    // The barrier: phase two's branches carry phase one's merged answer.
    let second_phase: Vec<&String> = prompts.iter().filter(|p| p.starts_with("gamma")).collect();
    assert_eq!(second_phase.len(), 1);
    assert!(
        second_phase[0].contains("merged-one"),
        "phase two must read phase one: {:?}",
        second_phase[0]
    );
    // And phase one's branches carry nothing from phase two.
    let first_phase: Vec<&String> = prompts.iter().filter(|p| p.starts_with("alpha")).collect();
    assert!(!first_phase[0].contains("INPUT"), "{:?}", first_phase[0]);
}

#[test]
fn parallel_reconvened_lets_the_second_round_see_what_the_whole_found() {
    let source = format!(
        r#"(
          (# std/parallel)
          {ONCE}
          (std-reconvened "chair" once "alpha" "beta"))"#
    );
    let (result, oracle) = run(&source, &["a", "b", "the-summary", "a2", "b2", "settled"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // Four worker firings — two inputs, twice each — plus two mediations.
    assert_eq!(oracle.calls(), 6);
    let prompts = oracle.prompts();
    let alphas: Vec<&String> = prompts.iter().filter(|p| p.starts_with("alpha")).collect();
    assert_eq!(alphas.len(), 2, "each input is read once per round");
    // Round one is isolated; round two reads the merged whole.
    assert!(!alphas[0].contains("INPUT"), "{:?}", alphas[0]);
    assert!(alphas[1].contains("the-summary"), "{:?}", alphas[1]);
    // Still isolated FROM EACH OTHER in round two: alpha cannot see beta's
    // second reading, only the merge that preceded them both.
    assert!(!alphas[1].contains("b2"), "{:?}", alphas[1]);
}

#[test]
fn parallel_reduced_ends_in_work_rather_than_in_a_judgement() {
    let source = format!(
        r#"(
          (# std/parallel)
          {ONCE}
          (std-reduced "write the note" once "alpha" "beta" "gamma"))"#
    );
    let (result, oracle) = run(&source, &["a", "b", "c", "the-note"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // Three mapped firings, a free `(.)` gather, and one reduce.
    assert_eq!(oracle.calls(), 4);
    let prompts = oracle.prompts();
    let reduce = prompts.last().expect("the reduce fires last");
    assert!(reduce.starts_with("write the note"), "{reduce}");
    assert!(
        reduce.contains('a') && reduce.contains('b') && reduce.contains('c'),
        "the reduce reads the gathered whole: {reduce}"
    );
    assert_eq!(result.output.as_deref(), Some("the-note"));
}

/// The whole standard library type-checks as one program.
///
/// Every module is verified on its own during authoring, but a module
/// alone cannot see a conflict with a module it never mentions — and the
/// library is loaded as ONE merged program, so a tag used at two arities
/// in two different files refuses every program that imports `std`. That
/// is exactly what happened while the library was being typed: `[Panel]`
/// was declared over six factors in `std/committee` and four in
/// `std/thought`, each file clean by itself and the pair fatal together.
///
/// This test exists so that class of mistake is caught by intent rather
/// than as a side effect of a test about name shadowing.
#[test]
fn the_whole_standard_library_typechecks_as_one_program() {
    let source = "((# std) (.))";
    let expr = parse(source).expect("parse");
    let oracle = Scripted::new(&[]);
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate(&expr, &mut record, &oracle);
    let refusals: Vec<&RuntimeDiagnostic> = run
        .diagnostics
        .iter()
        .filter(|d| matches!(d, RuntimeDiagnostic::TypeMismatch { .. }))
        .collect();
    assert!(
        refusals.is_empty(),
        "the standard library does not type-check as a whole:\n{refusals:#?}"
    );
}

/// The library actually carries types, rather than passing the check above
/// by declaring nothing at all.
///
/// A floor, not a target: it exists so that deleting declarations wholesale
/// fails loudly. Raise it when the library is typed further.
#[test]
fn the_standard_library_declares_types_for_its_own_macros() {
    let declared: usize = std_modules()
        .iter()
        .map(|(_, source)| {
            source
                .lines()
                .filter(|line| line.trim_start().starts_with("(_ "))
                .count()
        })
        .sum();
    assert!(
        declared >= 120,
        "only {declared} type declarations across the standard library"
    );
}
