//! `(' block)`: learned functions — parsing, identity, the teach/recall cycle,
//! input routing, host failures and the wrappers that must forward to the host.

mod support;

use std::cell::RefCell;
use std::collections::BTreeMap;

use rebis_lang::{
    format, learned_function_id, orchestrate, parse, tree, typecheck, Checkpointed, ExecutionEvent,
    Expr, Journal, LearnCall, Oracle, RuntimeDiagnostic,
};
use support::{empty_record, ScriptedOracle};

/// (function, source, input, answer) as the host saw them.
type Observation = (String, String, Option<String>, String);

/// A host that learns by heart: it recalls an answer once it has observed the same
/// function answer the same input, and counts every prompt and observation.
#[derive(Default)]
struct Rote {
    learned: RefCell<BTreeMap<(String, Option<String>), String>>,
    observed: RefCell<Vec<Observation>>,
    prompts: RefCell<Vec<String>>,
    fail_recall: bool,
}

impl Oracle for Rote {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.prompts.borrow_mut().push(prompt.to_string());
        let head = prompt.lines().next().unwrap_or_default();
        Some(format!("taught:{head}"))
    }

    fn try_recall(&self, call: LearnCall<'_>) -> Result<Option<String>, String> {
        if self.fail_recall {
            return Err("learner offline".into());
        }
        let key = (call.function.to_string(), call.input.map(str::to_string));
        Ok(self.learned.borrow().get(&key).cloned())
    }

    fn observe(&self, call: LearnCall<'_>, answer: &str) {
        self.observed.borrow_mut().push((
            call.function.to_string(),
            call.source.to_string(),
            call.input.map(str::to_string),
            answer.to_string(),
        ));
        self.learned.borrow_mut().insert(
            (call.function.to_string(), call.input.map(str::to_string)),
            answer.to_string(),
        );
    }
}

fn learned(source: &str) -> Expr {
    match parse(source).unwrap() {
        Expr::Learn(body) => *body,
        other => panic!("not a learned function: {other:?}"),
    }
}

// ---- syntax ----------------------------------------------------------------------------------

#[test]
fn a_spaced_quote_after_the_paren_is_a_learned_function() {
    assert_eq!(
        learned(r#"(' "Classify the trade")"#),
        Expr::Prompt("Classify the trade".into())
    );
    assert!(matches!(learned(r#"(' (-> "a" "b"))"#), Expr::Forward(..)));
    // several operands are one block, as under `*` and `@`
    assert!(matches!(learned(r#"(' "a" "b")"#), Expr::Compose(items) if items.len() == 2));
}

#[test]
fn an_attached_quote_keeps_its_old_meaning() {
    // `('x "y")` is a group whose first item is a quoted `x`, exactly as before
    let expr = parse(r#"('x "y")"#).unwrap();
    assert!(!matches!(expr, Expr::Learn(_)), "{expr:?}");
    assert!(format(&expr).starts_with("('x"), "{}", format(&expr));
}

#[test]
fn an_empty_learned_function_is_an_error() {
    assert!(parse("(' )").is_err());
}

#[test]
fn learned_functions_round_trip_through_the_formatter() {
    for source in [
        r#"(' "Classify")"#,
        r#"(' (-> "draft" "verify"))"#,
        r#"(-> "data" (' "Classify"))"#,
    ] {
        let expr = parse(source).unwrap();
        assert_eq!(parse(&format(&expr)).unwrap(), expr, "{source}");
    }
    assert_eq!(
        format(&parse(r#"(' "Classify")"#).unwrap()),
        r#"(' "Classify")"#
    );
}

#[test]
fn static_tools_understand_learned_functions() {
    let expr = parse(r#"(-> "data" (' (-> "Classify" "Verify")))"#).unwrap();
    assert!(tree(&expr).contains("learned function"), "{}", tree(&expr));
    assert!(typecheck(&expr).is_empty(), "{:?}", typecheck(&expr));
}

// ---- identity --------------------------------------------------------------------------------

#[test]
fn the_function_is_named_by_its_canonical_source() {
    let id = learned_function_id(r#""Classify the trade""#);
    assert!(id.starts_with("lf-") && id.len() == 19, "{id}");
    assert_eq!(id, learned_function_id(r#""Classify the trade""#), "stable");
    assert_ne!(
        id,
        learned_function_id(r#""Classify the bet""#),
        "different block, different function"
    );
    // known value: the identity must never change between releases (learners key by it)
    assert_eq!(learned_function_id(""), "lf-cbf29ce484222325");
}

#[test]
fn the_same_block_in_different_programs_is_the_same_function() {
    let oracle = Rote::default();
    let mut seen = Vec::new();
    for source in [
        r#"(' "Summarize")"#,
        r#"(-> "first" (' "Summarize"))"#,
        r#"(~ digest () (' "Summarize")) (digest)"#,
    ] {
        let run = orchestrate(&parse(source).unwrap(), &mut empty_record(), &oracle);
        for event in run.events {
            match event {
                ExecutionEvent::LearnObserved { function, .. } => seen.push(("taught", function)),
                ExecutionEvent::LearnRecalled { function, .. } => seen.push(("recalled", function)),
                _ => {}
            }
        }
    }
    let id = learned_function_id(r#""Summarize""#);
    // the macro call has the first program's argument (none), so it is RECALLED: one function throughout
    assert_eq!(
        seen,
        vec![
            ("taught", id.clone()),
            ("taught", id.clone()),
            ("recalled", id)
        ]
    );
}

// ---- teach and recall ------------------------------------------------------------------------

#[test]
fn without_a_learner_the_wrapper_changes_nothing() {
    let wrapped = ScriptedOracle::answers(&[Some("draft"), Some("checked")]);
    let plain = ScriptedOracle::answers(&[Some("draft"), Some("checked")]);
    let a = orchestrate(
        &parse(r#"(' (-> "Write" "Check"))"#).unwrap(),
        &mut empty_record(),
        &wrapped,
    );
    let b = orchestrate(
        &parse(r#"(-> "Write" "Check")"#).unwrap(),
        &mut empty_record(),
        &plain,
    );
    assert_eq!(a.output, b.output);
    assert_eq!(wrapped.prompts(), plain.prompts());
    assert!(a.diagnostics.is_empty(), "{:?}", a.diagnostics);
    assert!(a
        .events
        .iter()
        .any(|e| matches!(e, ExecutionEvent::LearnObserved { .. })));
}

#[test]
fn a_taught_answer_is_recalled_without_running_the_block() {
    let oracle = Rote::default();
    let program = parse(r#"(-> "the input" (' (-> "Draft" "Verify")))"#).unwrap();

    let first = orchestrate(&program, &mut empty_record(), &oracle);
    let fired_first = oracle.prompts.borrow().len();
    assert_eq!(
        fired_first,
        3,
        "input + the block's two prompts: {:?}",
        oracle.prompts.borrow()
    );
    let observed = oracle.observed.borrow().clone();
    assert_eq!(observed.len(), 1);
    let (function, source, input, answer) = &observed[0];
    assert_eq!(function, &learned_function_id(r#"(-> "Draft" "Verify")"#));
    assert_eq!(source, r#"(-> "Draft" "Verify")"#);
    assert_eq!(input.as_deref(), Some("taught:the input"));
    assert_eq!(Some(answer.clone()), first.output);

    let second = orchestrate(&program, &mut empty_record(), &oracle);
    assert_eq!(second.output, first.output, "the same answer");
    assert_eq!(
        oracle.prompts.borrow().len(),
        fired_first + 1,
        "only the input prompt fired again"
    );
    assert!(second.events.iter().any(|e| matches!(
        e, ExecutionEvent::LearnRecalled { answer, .. } if Some(answer.clone()) == first.output)));
    assert!(!second
        .events
        .iter()
        .any(|e| matches!(e, ExecutionEvent::LearnObserved { .. })));
    assert_eq!(
        oracle.observed.borrow().len(),
        1,
        "a recalled answer is never observed"
    );
}

#[test]
fn a_recalled_answer_flows_on_like_the_blocks_own() {
    let oracle = Rote::default();
    let program = parse(r#"(-> (' "Draft") "Polish")"#).unwrap();
    let _ = orchestrate(&program, &mut empty_record(), &oracle);
    let before = oracle.prompts.borrow().len();
    let second = orchestrate(&program, &mut empty_record(), &oracle);
    let prompts = oracle.prompts.borrow();
    assert_eq!(prompts.len(), before + 1, "only `Polish` fired");
    assert_eq!(prompts.last().unwrap(), "Polish\n\nINPUT:\ntaught:Draft");
    assert_eq!(second.output.as_deref(), Some("taught:Polish"));
}

#[test]
fn a_different_argument_is_not_recalled() {
    let oracle = Rote::default();
    let _ = orchestrate(
        &parse(r#"(-> "a" (' "Classify"))"#).unwrap(),
        &mut empty_record(),
        &oracle,
    );
    let run = orchestrate(
        &parse(r#"(-> "b" (' "Classify"))"#).unwrap(),
        &mut empty_record(),
        &oracle,
    );
    assert!(!run
        .events
        .iter()
        .any(|e| matches!(e, ExecutionEvent::LearnRecalled { .. })));
    assert_eq!(oracle.observed.borrow().len(), 2);
}

#[test]
fn a_block_that_answers_nothing_is_not_observed() {
    let oracle = ScriptedOracle::answers(&[None]);
    let run = orchestrate(
        &parse(r#"(' "Maybe")"#).unwrap(),
        &mut empty_record(),
        &oracle,
    );
    assert!(run.output.is_none());
    assert!(!run
        .events
        .iter()
        .any(|e| matches!(e, ExecutionEvent::LearnObserved { .. })));
}

#[test]
fn a_failing_learner_is_reported_and_the_block_runs() {
    let oracle = Rote {
        fail_recall: true,
        ..Rote::default()
    };
    let run = orchestrate(
        &parse(r#"(' "Classify")"#).unwrap(),
        &mut empty_record(),
        &oracle,
    );
    assert_eq!(run.output.as_deref(), Some("taught:Classify"));
    assert!(run.diagnostics.iter().any(|d| matches!(
        d, RuntimeDiagnostic::OracleFailure { message } if message == "learner offline")));
}

#[test]
fn a_checkpointed_host_still_learns_and_recalls() {
    let inner = Rote::default();
    let journal = Journal::new();
    let host = Checkpointed::new(&inner, &journal);
    let program = parse(r#"(' "Classify")"#).unwrap();
    let _ = orchestrate(&program, &mut empty_record(), &host);
    assert_eq!(inner.observed.borrow().len(), 1, "observe is forwarded");
    let run = orchestrate(&program, &mut empty_record(), &host);
    assert!(
        run.events
            .iter()
            .any(|e| matches!(e, ExecutionEvent::LearnRecalled { .. })),
        "recall is forwarded"
    );
}

// ---- model graphs and the teacher's trace ----------------------------------------------------

use rebis_lang::{ModelGraph, ModelNode, NodeAnswer};

fn graph_of(source: &str) -> ModelGraph {
    ModelGraph::of(&learned(source))
}

#[test]
fn a_block_compiles_to_its_model_graph() {
    let g = graph_of(r#"(' (-> "features" ([decide] "momentum" "value") "side"))"#);
    assert_eq!(g.function, learned_function_id(&g.source));
    let ModelNode::Chain { id, stages } = &g.root else {
        panic!("{:?}", g.root)
    };
    assert_eq!(id, "0");
    assert_eq!(stages.len(), 3);
    assert_eq!(
        stages[0],
        ModelNode::Module {
            id: "0.0".into(),
            name: "features".into()
        }
    );
    let ModelNode::Gate {
        mediator, branches, ..
    } = &stages[1]
    else {
        panic!("{:?}", stages[1])
    };
    assert_eq!(branches.len(), 2);
    assert_eq!(
        **mediator,
        ModelNode::Module {
            id: "0.1.2".into(),
            name: "decide".into()
        }
    );
    let names: Vec<_> = g
        .modules()
        .iter()
        .map(|m| match m {
            ModelNode::Module { name, .. } => name.clone(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        names,
        ["features", "momentum", "value", "decide", "side"],
        "execution order"
    );
}

#[test]
fn nested_arrows_flatten_and_wrappers_are_transparent() {
    let a = graph_of(r#"(' (-> (-> "a" "b") "c"))"#);
    let b = graph_of(r#"(' (<- "c" (-> "a" "b")))"#);
    let c = graph_of(r#"(' (>-< (-> "a" "b" "c")))"#);
    for g in [&a, &b, &c] {
        let ModelNode::Chain { stages, .. } = &g.root else {
            panic!("{:?}", g.root)
        };
        assert_eq!(stages.len(), 3, "{:?}", g.root);
    }
    assert_eq!(a.root, b.root, "a backflow is the same data flow");
    assert_eq!(a.root, c.root, "unthought changes how, not what");
}

#[test]
fn thought_is_deliberation_and_imagination_is_its_own_node() {
    let g =
        graph_of(r#"(' (-> ?<"x"> (<-> (-> "weigh" "revise")) {"next price" "next flow"} "act"))"#);
    let ModelNode::Chain { stages, .. } = &g.root else {
        panic!("{:?}", g.root)
    };
    let ModelNode::Think { id, body } = &stages[1] else {
        panic!("{:?}", stages[1])
    };
    assert_eq!(id, "0.1");
    assert!(
        matches!(body.as_ref(), ModelNode::Chain { id, stages } if id == "0.1.0" && stages.len() == 2),
        "{body:?}"
    );
    let ModelNode::Imagine { id, parts } = &stages[2] else {
        panic!("{:?}", stages[2])
    };
    assert_eq!(id, "0.2");
    assert!(
        matches!(&parts[1], ModelNode::Module { id, name } if id == "0.2.1" && name == "next flow")
    );
    let names: Vec<_> = g
        .modules()
        .iter()
        .map(|m| match m {
            ModelNode::Module { name, .. } => name.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, ["weigh", "revise", "next price", "next flow", "act"]);
    let sexp = g.to_sexp();
    assert!(
        sexp.contains(r#"(:think :id "0.1" :body (:chain :id "0.1.0""#),
        "{sexp}"
    );
    assert!(
        sexp.contains(r#"(:imagine :id "0.2" :parts ((:module :id "0.2.0" :name "next price")"#),
        "{sexp}"
    );
    assert!(
        g.to_json().contains(r#""node":"think""#) && g.to_json().contains(r#""node":"imagine""#)
    );
}

#[test]
fn every_kind_of_node_serialises() {
    let g = graph_of(r#"(' ("plain" |(+ 1 2)| (summarize "x")))"#);
    let ModelNode::Parallel { parts, .. } = &g.root else {
        panic!("{:?}", g.root)
    };
    assert!(matches!(parts[0], ModelNode::Module { .. }));
    assert!(
        matches!(parts[1], ModelNode::Numeric { .. }),
        "{:?}",
        parts[1]
    );
    assert!(
        matches!(&parts[2], ModelNode::Module { name, .. } if name.starts_with("(summarize")),
        "{:?}",
        parts[2]
    );
    let sexp = g.to_sexp();
    assert!(
        sexp.starts_with(&format!("(:graph :function \"{}\" :source ", g.function)),
        "{sexp}"
    );
    assert!(
        sexp.contains(r#"(:module :id "0.0" :name "plain")"#),
        "{sexp}"
    );
    assert!(sexp.contains(r#"(:numeric :id "0.1""#), "{sexp}");
    let json = g.to_json();
    assert!(
        json.contains(r#"{"node":"module","id":"0.0","name":"plain"}"#),
        "{json}"
    );
    // quotes inside a prompt survive both encodings
    let q = graph_of(r#"(' "say \"hi\"")"#);
    assert!(
        q.to_sexp().contains(r#":name "say \"hi\"""#),
        "{}",
        q.to_sexp()
    );
}

/// Records the trace a host receives.
#[derive(Default)]
struct Tracing {
    traces: RefCell<Vec<(String, Vec<NodeAnswer>)>>,
}

impl Oracle for Tracing {
    fn fire(&self, prompt: &str) -> Option<String> {
        Some(format!("ans:{}", prompt.lines().next().unwrap_or_default()))
    }

    fn observe_trace(&self, call: LearnCall<'_>, answer: &str, nodes: &[NodeAnswer]) {
        assert!(
            call.graph.starts_with("(:graph :function"),
            "{}",
            call.graph
        );
        self.traces
            .borrow_mut()
            .push((answer.to_string(), nodes.to_vec()));
    }
}

#[test]
fn the_host_receives_every_modules_answer() {
    let host = Tracing::default();
    let run = orchestrate(
        &parse(r#"(-> "case" (' (-> "features" (["decide"] "momentum" "value") "side")))"#)
            .unwrap(),
        &mut empty_record(),
        &host,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    let traces = host.traces.borrow();
    assert_eq!(traces.len(), 1);
    let (answer, nodes) = &traces[0];
    assert_eq!(answer, "ans:side");
    let seen: Vec<(&str, &str)> = nodes
        .iter()
        .map(|n| (n.node.as_str(), n.name.as_str()))
        .collect();
    for expected in [
        ("0.0", "features"),
        ("0.1.0", "momentum"),
        ("0.1.1", "value"),
        ("0.2", "side"),
    ] {
        assert!(
            seen.contains(&expected),
            "{expected:?} missing from {seen:?}"
        );
    }
    assert!(
        nodes.iter().all(|n| n.answer == format!("ans:{}", n.name)),
        "{nodes:?}"
    );
}

#[test]
fn a_host_that_only_observes_still_learns() {
    // Rote implements observe alone: observe_trace's default forwards to it
    let oracle = Rote::default();
    let _ = orchestrate(
        &parse(r#"(' (-> "a" "b"))"#).unwrap(),
        &mut empty_record(),
        &oracle,
    );
    assert_eq!(oracle.observed.borrow().len(), 1);
}

#[test]
fn a_block_says_how_it_is_trained() {
    let g = graph_of(
        r#"(' (/ lora:qwen4:4b:epochs_3:rank_16 (: high (-> "Draft the reply" "Check the facts"))))"#,
    );
    assert_eq!(g.training.student.as_deref(), Some("lora:qwen4:4b"));
    assert_eq!(g.training.setting("epochs"), Some("3"));
    assert_eq!(g.training.setting("rank"), Some("16"));
    assert_eq!(g.training.capacity.as_deref(), Some("high"));
    assert!(g.training.inputs.is_empty());
    assert!(
        matches!(g.root, ModelNode::Chain { .. }),
        "routes and effort stay transparent to the graph"
    );
    assert!(g.to_sexp().contains(
        r#":training (:student "lora:qwen4:4b" :settings ("epochs" "3" "rank" "16") :capacity "high" :inputs ())"#
    ), "{}", g.to_sexp());
    assert!(g.to_json().contains(
        r#""training":{"student":"lora:qwen4:4b","settings":{"epochs":"3","rank":"16"}"#
    ));
}

#[test]
fn a_leading_stage_of_selectors_and_planes_is_the_input() {
    let g = graph_of(
        r#"(' (/ fool:epochs_8:lr_0.01 (: low (-> (?<"lm"> |(* lm tau)|) "Up or Down?"))))"#,
    );
    assert_eq!(g.training.student.as_deref(), Some("fool"));
    assert_eq!(
        g.training.settings,
        vec![("epochs".into(), "8".into()), ("lr".into(), "0.01".into())]
    );
    assert_eq!(
        g.training.inputs,
        vec![r#"?< "lm" >"#.to_string(), "|(* lm tau)|".to_string()]
    );
    let single = graph_of(r#"(' (-> ?<"price"> "judge"))"#);
    assert_eq!(single.training.inputs, vec![r#"?< "price" >"#.to_string()]);
    assert_eq!(single.training.student, None);
}

#[test]
fn a_block_that_says_nothing_has_no_training() {
    let g = graph_of(r#"(' (-> "a" "b"))"#);
    assert!(g.training.is_empty());
    assert!(!g.to_sexp().contains(":training"));
    assert!(!g.to_json().contains("training"));
}
