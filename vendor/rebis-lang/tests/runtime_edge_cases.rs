//! Orchestrator execution, limits, macro, routing, and event edge cases.

mod support;

use std::sync::Mutex;

use rebis_lang::{
    orchestrate, orchestrate_parallel, orchestrate_with_limits, orchestrate_with_observer, parse,
    ExecutionEvent, ExecutionScope, FlowDirection, ModuleName, ModuleResolver, Oracle,
    RuntimeDiagnostic, RuntimeLimits,
};
use support::{empty_record, MemoryModules, ScriptedOracle};

#[derive(Default)]
struct RoutingOracle {
    calls: Mutex<Vec<(String, Option<String>)>>,
}

struct NoModules;

impl ModuleResolver for NoModules {
    fn resolve(&self, _module: &ModuleName) -> Result<Option<String>, String> {
        Ok(None)
    }
}

impl Oracle for RoutingOracle {
    fn fire(&self, _prompt: &str) -> Option<String> {
        None
    }

    fn try_fire_routed(
        &self,
        prompt: &str,
        model: Option<&str>,
        _scope: &ExecutionScope,
        _call: usize,
    ) -> Result<Option<String>, String> {
        let head = prompt.lines().next().unwrap_or_default().to_string();
        self.calls
            .lock()
            .expect("routing call lock")
            .push((head.clone(), model.map(str::to_string)));
        Ok(Some(format!("answer-{head}")))
    }
}

#[test]
fn model_bindings_inherit_override_and_restore_at_any_depth() {
    let source = r#"
      ("default"
       (/ claude:opus5 (-> "outer" (/ ollama:qwen4:4b "inner")))
       (/ openrouter:anthropic/claude-opus-4 (["judge"] "left" "right"))
       "after")
    "#;
    let oracle = RoutingOracle::default();
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        *oracle.calls.lock().unwrap(),
        [
            ("default".to_string(), None),
            ("outer".to_string(), Some("claude:opus5".to_string())),
            ("inner".to_string(), Some("ollama:qwen4:4b".to_string())),
            (
                "left".to_string(),
                Some("openrouter:anthropic/claude-opus-4".to_string())
            ),
            (
                "right".to_string(),
                Some("openrouter:anthropic/claude-opus-4".to_string())
            ),
            (
                "judge".to_string(),
                Some("openrouter:anthropic/claude-opus-4".to_string())
            ),
            ("after".to_string(), None),
        ]
    );
}

#[test]
fn model_bindings_cross_parallel_square_scopes() {
    let source = r#"(/ claude:opus5 (["judge"] "left" (/ ollama:qwen4:4b "right")))"#;
    let oracle = RoutingOracle::default();
    let mut record = empty_record();
    let result = orchestrate_parallel(
        &parse(source).unwrap(),
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let mut calls = oracle.calls.into_inner().unwrap();
    calls.sort();
    assert_eq!(
        calls,
        [
            ("judge".to_string(), Some("claude:opus5".to_string())),
            ("left".to_string(), Some("claude:opus5".to_string())),
            ("right".to_string(), Some("ollama:qwen4:4b".to_string())),
        ]
    );
}

#[test]
fn model_bound_definitions_capture_their_route() {
    let source = r#"
      (/ claude:opus5 (~ pinned () "definition route"))
      (~ inherited () "call route")
      (pinned)
      (/ ollama:qwen4:4b (inherited))
    "#;
    let oracle = RoutingOracle::default();
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
        *oracle.calls.lock().unwrap(),
        [
            (
                "definition route".to_string(),
                Some("claude:opus5".to_string())
            ),
            (
                "call route".to_string(),
                Some("ollama:qwen4:4b".to_string())
            ),
        ]
    );
}

#[test]
fn zero_model_budget_is_completely_model_silent() {
    let oracle = ScriptedOracle::answers(&[Some("must not be used")]);
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse(r#"("one" "two")"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard().with_model_calls(0),
        &mut |_| {},
    );

    assert!(oracle.prompts().is_empty());
    assert!(result.firings.is_empty());
    assert!(record.is_empty());
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ModelCallLimit { limit: 0 }]
    );
    assert_eq!(
        result.events,
        [ExecutionEvent::Diagnostic(
            RuntimeDiagnostic::ModelCallLimit { limit: 0 }
        )]
    );
}

#[test]
fn model_limit_is_reported_once_while_structural_execution_continues() {
    let oracle = ScriptedOracle::answers(&[Some("first")]);
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse(r#"(-> ("one" "two") "three")"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard().with_model_calls(1),
        &mut |_| {},
    );

    assert_eq!(oracle.prompts(), ["one"]);
    assert_eq!(result.firings.len(), 1);
    assert_eq!(result.diagnostics.len(), 1);
    // The producer's own top-level answer is what routes now, not
    // everything fired along the way: `("one" "two")` answers with its LAST
    // item, and that item never got to fire (the budget was already spent),
    // so the routed value is empty even though "one" itself did fire and
    // answer "first" — a real loss of visibility versus the old
    // `answers_since` accumulation, and the exact tradeoff associativity
    // costs (`docs/ALGEBRA.md`).
    assert!(result.events.iter().any(|event| matches!(
        event,
        ExecutionEvent::FlowRouted {
            direction: FlowDirection::Forward,
            value
        } if value.is_empty()
    )));
}

#[test]
fn exact_macro_expansion_budget_succeeds_and_next_expansion_fails() {
    let source = r#"
      ((~ id (x) ',x)
       (id "first")
       (id "blocked"))
    "#;
    let oracle = ScriptedOracle::answers(&[Some("ok")]);
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse(source).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard().with_macro_expansions(1),
        &mut |_| {},
    );

    assert_eq!(oracle.prompts(), ["first"]);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ExpansionLimit {
            name: "id".to_string(),
            limit: 1,
        }]
    );
    assert!(matches!(
        result.events.first(),
        Some(ExecutionEvent::MacroExpanded { name, remaining: 0 }) if name == "id"
    ));
}

#[test]
fn zero_macro_budget_prevents_body_side_effects() {
    let oracle = ScriptedOracle::answers(&[Some("must not fire")]);
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse(r#"((~ work () "side effect") (work))"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard().with_macro_expansions(0),
        &mut |_| {},
    );
    assert!(oracle.prompts().is_empty());
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ExpansionLimit {
            name: "work".to_string(),
            limit: 0,
        }]
    );
}

#[test]
fn inversion_uses_the_ordinary_macro_expansion_budget() {
    let oracle = ScriptedOracle::answers(&[Some("must not fire")]);
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse(r#"((~ work () '(-> "one" "two")) (^ (work)))"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard().with_macro_expansions(0),
        &mut |_| {},
    );

    assert!(oracle.prompts().is_empty());
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ExpansionLimit {
            name: "work".to_string(),
            limit: 0,
        }]
    );
    assert!(result.events.contains(&ExecutionEvent::SyntaxInverted));
}

#[test]
fn every_provider_failure_has_start_diagnostic_finish_order() {
    let oracle = ScriptedOracle::results(vec![
        Err("timeout".to_string()),
        Err("connection reset".to_string()),
    ]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"("first" "second")"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert_eq!(result.firings.len(), 2);
    assert!(result.firings.iter().all(|firing| firing.answer.is_none()));
    assert!(record.is_empty());
    assert_eq!(result.events.len(), 6);
    for events in result.events.chunks_exact(3) {
        assert!(matches!(events[0], ExecutionEvent::PromptStarted { .. }));
        assert!(matches!(events[1], ExecutionEvent::Diagnostic(_)));
        assert!(matches!(events[2], ExecutionEvent::PromptFinished(_)));
    }
}

#[test]
fn declined_and_nothing_answers_are_traced_but_not_routed() {
    for first_answer in [None, Some("nothing"), Some("  NoThInG\n")] {
        let oracle = ScriptedOracle::answers(&[first_answer, Some("done")]);
        let mut record = empty_record();
        let result = orchestrate(
            &parse(r#"(-> "producer" "consumer")"#).unwrap(),
            &mut record,
            &oracle,
        );
        assert_eq!(oracle.prompts(), ["producer", "consumer"]);
        assert_eq!(result.output.as_deref(), Some("done"));
        assert_eq!(record.len(), 1);
    }
}

#[test]
fn empty_answer_remains_a_real_structural_value() {
    let oracle = ScriptedOracle::answers(&[Some(""), Some("consumed")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"(-> "producer" "consumer")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts(), ["producer", "consumer\n\nINPUT:\n"]);
    assert_eq!(result.output.as_deref(), Some("consumed"));
    assert_eq!(record.len(), 1);
}

#[test]
fn nested_forward_flow_routes_only_the_immediately_prior_answer() {
    // `(-> (-> a b) c)`: `c` sees only `b`'s answer, not `a`'s — the
    // property that makes composition associative (`docs/ALGEBRA.md`).
    let oracle = ScriptedOracle::answers(&[Some("A"), Some("B"), Some("C")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"(-> (-> "a" "b") "c")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts()[0], "a");
    assert_eq!(oracle.prompts()[1], "b\n\nINPUT:\nA");
    assert_eq!(oracle.prompts()[2], "c\n\nINPUT:\nB");
    assert_eq!(result.output.as_deref(), Some("C"));
}

#[test]
fn nested_backflow_executes_producers_from_right_to_left() {
    let oracle = ScriptedOracle::answers(&[Some("C"), Some("B"), Some("A")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"(<- "a" (<- "b" "c"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts()[0], "c");
    assert_eq!(oracle.prompts()[1], "b\n\nINPUT:\nC");
    assert_eq!(oracle.prompts()[2], "a\n\nINPUT:\nB");
    assert_eq!(result.output.as_deref(), Some("A"));
}

#[test]
fn ordinary_square_isolates_branch_reports_from_incoming_context() {
    let oracle = ScriptedOracle::answers(&[
        Some("upstream"),
        Some("left"),
        Some("right"),
        Some("merged"),
    ]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"(-> "source" (["merge"] "left" "right"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    let prompts = oracle.prompts();
    assert!(prompts[1].contains("upstream"));
    assert!(prompts[2].contains("upstream"));
    assert_eq!(
        prompts[3],
        "merge\n\nINPUT:\nRESULT 1:\nleft\n\nRESULT 2:\nright"
    );
    assert_eq!(result.output.as_deref(), Some("merged"));
}

#[test]
fn percent_conditionals_are_lazy_but_squares_are_eager() {
    let lazy_source = r#"
      ((~ choose () "decision")
       (% (choose) "one branch" "zero branch"))
    "#;
    let lazy_oracle = ScriptedOracle::answers(&[Some("1"), Some("selected")]);
    let mut lazy_record = empty_record();
    let lazy = orchestrate(&parse(lazy_source).unwrap(), &mut lazy_record, &lazy_oracle);
    assert_eq!(lazy_oracle.prompts(), ["decision", "one branch"]);
    assert!(lazy
        .events
        .contains(&ExecutionEvent::BranchSelected { decision: true }));

    let eager_source = r#"
      ((~ merge () "mediator")
       ([(merge)] "one" "two" "three"))
    "#;
    let eager_oracle = ScriptedOracle::answers(&[Some("1"), Some("2"), Some("3"), Some("merged")]);
    let mut eager_record = empty_record();
    let eager = orchestrate(
        &parse(eager_source).unwrap(),
        &mut eager_record,
        &eager_oracle,
    );
    assert_eq!(&eager_oracle.prompts()[..3], ["one", "two", "three"]);
    assert!(eager_oracle.prompts()[3].starts_with("mediator\n\nINPUT:"));
    assert!(!eager
        .events
        .iter()
        .any(|event| matches!(event, ExecutionEvent::BranchSelected { .. })));
}

#[test]
fn missing_conditional_value_reports_both_underlying_and_condition_errors() {
    let oracle = ScriptedOracle::default();
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"(% (undefined) "yes" "no")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(
        result.diagnostics,
        [
            RuntimeDiagnostic::UndefinedMacro {
                name: "undefined".to_string()
            },
            RuntimeDiagnostic::InvalidCondition { value: None },
        ]
    );
    assert!(oracle.prompts().is_empty());
}

#[test]
fn unquoted_macro_body_substitutes_a_whole_expression() {
    let oracle = ScriptedOracle::answers(&[Some("answer")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"((~ identity (x) x) (identity ("nested prompt")))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts(), ["nested prompt"]);
    assert_eq!(result.output.as_deref(), Some("answer"));
}

#[test]
fn a_non_symbol_higher_order_argument_expands_as_data_not_as_a_call_head() {
    let source = r#"
      ((~ apply (worker x) '(,worker ,x))
       (apply "not a macro name" "payload"))
    "#;
    let oracle = ScriptedOracle::answers(&[Some("first"), Some("second")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["not a macro name", "payload"]);
    assert_eq!(result.output.as_deref(), Some("second"));
    assert!(result.diagnostics.is_empty());
}

#[test]
fn definitions_are_lexical_and_later_definitions_shadow_earlier_ones() {
    let source = r#"
      ((~ value () "outer-old")
       (~ value () "outer-new")
       ((~ value () "inner") (value))
       (value))
    "#;
    let oracle = ScriptedOracle::answers(&[Some("inner answer"), Some("outer answer")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["inner", "outer-new"]);
    assert_eq!(result.output.as_deref(), Some("outer answer"));
}

#[test]
fn inner_definition_does_not_leak_to_a_later_sibling() {
    let source = r#"(((~ private () "inside") (private)) (private))"#;
    let oracle = ScriptedOracle::answers(&[Some("inside answer")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["inside"]);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::UndefinedMacro {
            name: "private".to_string()
        }]
    );
}

#[test]
fn observer_event_stream_is_identical_to_the_retained_trace() {
    let source = r#"
      ((~ route (x) '(-> ,x "consume"))
       (route "produce"))
    "#;
    let oracle = ScriptedOracle::answers(&[Some("value"), Some("done")]);
    let mut record = empty_record();
    let mut observed = Vec::new();
    let result = orchestrate_with_observer(
        &parse(source).unwrap(),
        &mut record,
        &oracle,
        &mut |event| observed.push(event.clone()),
    );
    assert_eq!(observed, result.events);
    assert!(matches!(
        observed.as_slice(),
        [
            ExecutionEvent::MacroExpanded { .. },
            ExecutionEvent::PromptStarted { .. },
            ExecutionEvent::PromptFinished(_),
            ExecutionEvent::FlowRouted { .. },
            ExecutionEvent::PromptStarted { .. },
            ExecutionEvent::PromptFinished(_),
        ]
    ));
}

#[test]
fn every_diagnostic_is_mirrored_once_in_the_event_stream() {
    let oracle = ScriptedOracle::results(vec![Err("offline".to_string())]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"("fails" (missing))"#).unwrap(),
        &mut record,
        &oracle,
    );
    let event_diagnostics: Vec<_> = result
        .events
        .iter()
        .filter_map(|event| match event {
            ExecutionEvent::Diagnostic(diagnostic) => Some(diagnostic.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(event_diagnostics, result.diagnostics);
}

#[test]
fn a_dream_answers_its_body_and_marks_that_answer_to_be_kept() {
    // `!` fires nothing of its own: one prompt in, one call out, and the
    // program's answer is the body's answer unchanged.
    let oracle = ScriptedOracle::answers(&[Some("the queue retries three times")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(! "study the queue")"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert_eq!(oracle.prompts().len(), 1, "a dream fired something itself");
    assert_eq!(run.output.as_deref(), Some("the queue retries three times"));
    assert_eq!(
        run.kept,
        vec!["the queue retries three times".to_string()],
        "the answer was not marked to outlive the run"
    );

    // Undreamt answers are still remembered *within* the run — that is what a
    // flashback reads — they are simply not marked to survive it.
    let oracle = ScriptedOracle::answers(&[Some("one"), Some("two")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"("plain" (! "kept"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(run.kept, vec!["two".to_string()], "only the dream is kept");
    assert!(
        !record.recall("one", 4, 512).lines.is_empty(),
        "the undreamt answer left the record entirely"
    );
}

#[test]
fn a_declined_answer_is_never_kept() {
    // `nothing` is how the language declines, and a decline is not evidence —
    // the same rule every other append follows.
    for declined in [Some("nothing"), Some("  NOTHING  "), None] {
        let oracle = ScriptedOracle::answers(&[declined]);
        let mut record = empty_record();
        let run = orchestrate(&parse(r#"(! "ask")"#).unwrap(), &mut record, &oracle);
        assert!(
            run.kept.is_empty(),
            "a declined answer was kept: {declined:?}"
        );
    }
}

#[test]
fn a_binding_fires_its_value_once_however_often_the_name_is_used() {
    // The whole feature. A macro parameter substitutes syntax, so a parameter
    // written three times fires three times; a bound name is a name.
    let oracle = ScriptedOracle::answers(&[Some("the draft"), Some("done")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= draft "write it" ($ "check " draft " against " draft))"#).unwrap(),
        &mut record,
        &oracle,
    );

    let prompts = oracle.prompts();
    assert_eq!(
        prompts.len(),
        2,
        "the value fired more than once: {prompts:?}"
    );
    assert_eq!(prompts[0], "write it");
    assert_eq!(
        prompts[1], "check the draft against the draft",
        "the name did not stand for the answer in both places"
    );
    assert_eq!(run.output.as_deref(), Some("done"));
}

#[test]
fn the_value_a_program_judges_is_the_value_it_returns() {
    // Without a binding this is unwritable: mentioning a value twice means
    // firing it twice, and a model fired twice answers twice. `std-stabilize`
    // judged one stepped draft and returned another.
    let oracle = ScriptedOracle::answers(&[Some("first draft"), Some("1"), Some("second draft")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= next "step" (% "judge" next "again"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(
        run.output.as_deref(),
        Some("first draft"),
        "the returned value was not the judged one"
    );
    // Three answers were scripted; only two were needed, because `next` in the
    // accepted branch cost nothing.
    assert_eq!(
        oracle.prompts(),
        vec!["step".to_string(), "judge".to_string()]
    );
}

#[test]
fn a_binding_shadows_and_restores_like_a_port() {
    let oracle = ScriptedOracle::answers(&[
        Some("outer"),
        Some("inner"),
        Some("x"),
        Some("y"),
        Some("last"),
    ]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= n "one" (($ "a" n) (= n "two" ($ "b" n)) ($ "c" n)))"#).unwrap(),
        &mut record,
        &oracle,
    );
    let prompts = oracle.prompts();
    assert_eq!(prompts[0], "one", "{prompts:?}");
    assert_eq!(
        prompts[1], "aouter",
        "the outer name did not stand for its answer"
    );
    assert_eq!(prompts[2], "two");
    assert_eq!(
        prompts[3], "bx",
        "the inner binding did not shadow the outer"
    );
    // The inner binding is gone; the outer one is back.
    assert_eq!(
        prompts[4], "couter",
        "the shadowed binding was not restored: {prompts:?}"
    );
    assert_eq!(run.output.as_deref(), Some("last"));
}

#[test]
fn a_declined_value_binds_the_name_to_nothing_and_says_so() {
    let oracle = ScriptedOracle::answers(&[Some("nothing"), Some("carried on")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= n "ask" ($ "with " n))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(
        run.diagnostics
            .iter()
            .any(|diagnostic| matches!(diagnostic, RuntimeDiagnostic::UnboundValue { name } if name == "n")),
        "an unbound name was not reported: {:?}",
        run.diagnostics
    );
    // The body still runs, and the name stands for NOTHING rather than for its
    // own spelling. That is what lets a body ask whether its value said
    // anything: bound to the word `n`, the question would be about the name the
    // author picked. std/correspondence's std-memo is the cache this makes
    // writable.
    assert_eq!(oracle.prompts()[1], "with ");
}

#[test]
fn a_loop_iterates_without_consuming_the_host_stack() {
    // A Rebis loop is a macro calling itself through a gate, so before the tail
    // positions were trampolined every round cost several Rust frames and the
    // language's iteration depth was bounded by the host's stack. That is what
    // the expansion budget was really protecting — its own comment says so.
    //
    // Two thousand rounds is roughly an order of magnitude past where the old
    // shape ran out of stack in a test thread, and it runs here in the default
    // thread rather than a widened one.
    const ROUNDS: usize = 2_000;
    let mut answers: Vec<Option<&str>> = Vec::new();
    for _ in 0..ROUNDS {
        answers.push(Some("0"));
        answers.push(Some("step"));
    }
    answers.push(Some("1"));
    let oracle = ScriptedOracle::answers(&answers);
    let mut record = empty_record();
    let run = orchestrate_with_limits(
        &parse(
            r#"((~ step (v) "advance")
                (~ done (v) "finished?")
                (~ spin (v) (% (done v) v (= next (step v) (spin next))))
                (spin "seed"))"#,
        )
        .unwrap(),
        &mut record,
        &oracle,
        &NoModules,
        // Both budgets are raised, and what that leaves is the real bound:
        // model calls. An expansion is a structural step and a stack frame used
        // to be a hidden third limit; now a loop runs until it has asked as
        // many questions as it is allowed to ask.
        RuntimeLimits::default()
            .with_macro_expansions(ROUNDS * 4)
            .with_model_calls(ROUNDS * 4),
        &mut |_| {},
    );

    assert!(
        !run.diagnostics
            .iter()
            .any(|d| matches!(d, RuntimeDiagnostic::ExpansionLimit { .. })),
        "the loop did not get to run: {:?}",
        run.diagnostics
    );
    assert_eq!(run.output.as_deref(), Some("step"));
    // Every round fired its step exactly once, so the firings are linear in the
    // rounds rather than quadratic in them.
    assert_eq!(oracle.prompts().len(), ROUNDS * 2 + 1);
}

#[test]
fn a_loaded_file_is_in_scope_for_the_block_that_frames_with_it() {
    // Attachments ride the VALUE, and `+` is what puts a value in scope. So a
    // picture is visible to the prompts written inside the framing and to
    // nothing else — not before it, not after it, and not merely wherever the
    // value's text happened to flow, which a value-tracking rule would get
    // wrong and which is invisible in the source.
    use rebis_lang::Inlet;
    use std::sync::Mutex;

    struct Pictures;
    impl Inlet for Pictures {
        fn ask(&self, _label: Option<&str>) -> Option<rebis_lang::Received> {
            None
        }
        fn load(&self, source: &str) -> Option<rebis_lang::Received> {
            Some(rebis_lang::Received {
                text: source.to_string(),
                attachments: vec![rebis_lang::Attachment {
                    media_type: "image/png".to_string(),
                    name: source.to_string(),
                    bytes: vec![0x89, b'P', b'N', b'G'],
                }],
            })
        }
    }

    #[derive(Default)]
    struct Watching {
        seen: Mutex<Vec<(String, usize)>>,
    }
    impl Oracle for Watching {
        fn fire(&self, _prompt: &str) -> Option<String> {
            Some("ok".to_string())
        }
        fn try_fire_attached(
            &self,
            prompt: &str,
            attached: &[rebis_lang::Attachment],
            _model: Option<&str>,
            _scope: &ExecutionScope,
            _call: usize,
        ) -> Result<Option<String>, String> {
            // The WHOLE prompt: framing comes first now, so its own text is
            // no longer the first line.
            self.seen
                .lock()
                .unwrap()
                .push((prompt.to_string(), attached.len()));
            Ok(Some("ok".to_string()))
        }
    }

    let oracle = Watching::default();
    let mut record = empty_record();
    let run = rebis_lang::orchestrate_with_inlet(
        &parse(
            r#"("before"
                (+ (&: "bug.png") ("inside" "also inside"))
                "after")"#,
        )
        .unwrap(),
        &mut record,
        &oracle,
        &NoModules,
        &Pictures,
        RuntimeLimits::default(),
        &mut |_| {},
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);

    let seen = oracle.seen.lock().unwrap().clone();
    let count = |prompt: &str| {
        seen.iter()
            .find(|(text, _)| text.contains(prompt))
            .map_or_else(
                || panic!("{prompt} never fired: {seen:?}"),
                |(_, files)| *files,
            )
    };
    assert_eq!(
        count("before"),
        0,
        "a file was visible before it was loaded"
    );
    assert_eq!(count("inside"), 1);
    assert_eq!(
        count("also inside"),
        1,
        "only one prompt in the block could see it"
    );
    assert_eq!(count("after"), 0, "the file outlived its framing");
}

#[test]
fn a_text_only_host_is_untouched_by_the_attachment_seam() {
    // Both new methods are defaulted, so a host that knows nothing about files
    // implements nothing and behaves exactly as it did — and a program that
    // attaches one still runs, with the file simply unseen.
    let oracle = ScriptedOracle::answers(&[Some("answered")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(+ (&: "./picture.png") "work on it")"#).unwrap(),
        &mut record,
        &oracle,
    );
    // `load` defaults to None, so a host grants filesystem access by writing
    // the method rather than by forgetting to forbid it. The program still
    // runs; it is simply framed by nothing.
    assert!(run
        .diagnostics
        .iter()
        .any(|d| matches!(d, RuntimeDiagnostic::InputUnavailable { .. })));
    assert_eq!(run.output.as_deref(), Some("answered"));
}

#[test]
fn a_framed_file_reaches_every_prompt_the_framing_reaches() {
    // The whole chain in one program: `&:` loads, `+` frames, and every prompt
    // inside gets both the framing text and the bytes. Outside it, neither.
    use rebis_lang::{Attachment, Received};
    use std::sync::Mutex;

    struct Files;
    impl rebis_lang::Inlet for Files {
        fn ask(&self, _label: Option<&str>) -> Option<Received> {
            None
        }
        fn load(&self, source: &str) -> Option<Received> {
            Some(Received {
                text: source.to_string(),
                attachments: vec![Attachment {
                    media_type: "image/png".to_string(),
                    name: source.to_string(),
                    bytes: vec![0x89, b'P', b'N', b'G'],
                }],
            })
        }
    }

    #[derive(Default)]
    struct Wire {
        sent: Mutex<Vec<(String, usize)>>,
    }
    impl Oracle for Wire {
        fn fire(&self, _prompt: &str) -> Option<String> {
            Some("ok".to_string())
        }
        fn try_fire_attached(
            &self,
            prompt: &str,
            attached: &[Attachment],
            _model: Option<&str>,
            _scope: &ExecutionScope,
            _call: usize,
        ) -> Result<Option<String>, String> {
            self.sent
                .lock()
                .unwrap()
                .push((prompt.to_string(), attached.len()));
            Ok(Some("ok".to_string()))
        }
    }

    let oracle = Wire::default();
    let mut record = empty_record();
    let run = rebis_lang::orchestrate_with_inlet(
        &parse(
            r#"("outside"
                (+ (&: "./bug.png") ("look at it" "measure it"))
                "after")"#,
        )
        .unwrap(),
        &mut record,
        &oracle,
        &NoModules,
        &Files,
        RuntimeLimits::default(),
        &mut |_| {},
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);

    let sent = oracle.sent.lock().unwrap().clone();
    let find = |needle: &str| {
        sent.iter()
            .find(|(prompt, _)| prompt.contains(needle))
            .unwrap_or_else(|| panic!("{needle} never fired: {sent:?}"))
            .clone()
    };
    // Inside: framed with the file's name, and carrying its bytes.
    for inside in ["look at it", "measure it"] {
        let (prompt, files) = find(inside);
        assert!(prompt.starts_with("./bug.png"), "not framed: {prompt:?}");
        assert_eq!(files, 1, "the bytes did not reach {inside}");
    }
    // Outside: neither.
    for outside in ["outside", "after"] {
        let (prompt, files) = find(outside);
        assert_eq!(prompt, outside, "framing escaped its block: {prompt:?}");
        assert_eq!(files, 0);
    }
}
