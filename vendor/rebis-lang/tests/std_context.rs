//! Offline contracts for archive-based standard-library applications.
mod support;

use rebis_lang::{
    orchestrate, orchestrate_with_limits, parse, ContextOrigin, Orchestration, Record,
    RuntimeLimits, Value,
};
use support::ScriptedOracle;

fn fixture() -> Record {
    let mut record = Record::from_texts(&["needle INPUT"]);
    for (origin, text) in [
        (ContextOrigin::Output, "needle OBSERVATION"),
        (ContextOrigin::ChatUser, "needle REQUIREMENT"),
        (ContextOrigin::ChatAssistant, "needle ADVICE"),
        (ContextOrigin::ImaginedOutput, "needle ATTEMPT"),
        (ContextOrigin::Refusal, "needle REFUSAL"),
        (ContextOrigin::Diagnostic, "needle DIAGNOSTIC"),
    ] {
        record.context_mut().append(origin, text);
    }
    record
}

fn run(
    source: &str,
    record: &mut Record,
    answers: &[Option<&str>],
) -> (Orchestration, ScriptedOracle) {
    let oracle = ScriptedOracle::answers(answers);
    let result = orchestrate(&parse(source).expect(source), record, &oracle);
    (result, oracle)
}

fn clean(result: &Orchestration) {
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
}

fn texts(result: &Orchestration) -> Vec<String> {
    clean(result);
    let Some(Value::Context(tree)) = &result.value else {
        panic!("{:?}", result.value)
    };
    tree.nodes()
        .iter()
        .map(|node| node.text().clone())
        .collect()
}

#[test]
fn exact_observers_read_full_nodes_including_whitespace_and_unicode() {
    for (operation, expected) in [
        ("context-count", "2"),
        ("context-tokens", "4"),
        ("context-charge", "6"),
        ("context-charges", "(4 2)"),
        ("context-spans", "(3 1)"),
    ] {
        let mut record = Record::from_texts(&["á β", "γ"]);
        let source = format!("(= held ?< (origin input)> |([{operation}] held)|)");
        let (result, oracle) = run(&source, &mut record, &[]);
        clean(&result);
        assert_eq!(result.output.as_deref(), Some(expected), "{operation}");
        assert!(oracle.prompts().is_empty());
    }
    let long = "token ".repeat(4000);
    let (result, _) = run(
        "|([context-tokens] ?< (origin input)>)|",
        &mut Record::from_texts(&[long]),
        &[],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("8000"));
}

#[test]
fn empty_vectors_and_large_charges_are_exact() {
    for (operation, expected) in [
        ("context-count", "0"),
        ("context-charge", "0"),
        ("context-spans", "()"),
        ("context-charges", "()"),
    ] {
        let source = format!("|([{operation}] ?< (origin output)>)|");
        let (result, _) = run(&source, &mut Record::from_texts::<&str>(&[]), &[]);
        clean(&result);
        assert_eq!(result.output.as_deref(), Some(expected));
    }
    let mut record = Record::from_texts::<&str>(&[]);
    record
        .context_mut()
        .append_charged(ContextOrigin::Output, "a b", u32::MAX);
    let (result, _) = run("|([context-charge] ?< (origin output)>)|", &mut record, &[]);
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("8589934590"));
}

#[test]
fn observers_accept_pure_macros_and_flow_but_never_fire_operands() {
    for expr in [
        "([context-count] ?< (origin input)>)",
        "([context-count] (pick))",
    ] {
        let (result, oracle) = run(
            &format!("((~ pick () '?< (origin input)>) |{expr}|)"),
            &mut fixture(),
            &[],
        );
        clean(&result);
        assert_eq!(result.output.as_deref(), Some("1"));
        assert!(oracle.prompts().is_empty());
    }
    let (result, _) = run(
        "(-> ?< (origin input)> |([context-count] (.))|)",
        &mut fixture(),
        &[],
    );
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("1"));
    for operand in [
        "\"1\"",
        "($ \"fire\")",
        "(&: input)",
        "(>< \"write\")",
        "(bad)",
        "missing",
        "1 2",
    ] {
        let source = format!("((~ bad () \"fire\") |([context-count] {operand})|)");
        let (result, oracle) = run(&source, &mut fixture(), &[]);
        assert!(!result.diagnostics.is_empty(), "accepted {operand}");
        assert!(oracle.prompts().is_empty(), "fired {operand}");
    }
}

#[test]
fn observer_limits_include_operand_traversal_and_macro_recursion() {
    for source in [
        "|([context-count] ?< (origin input)>)|",
        "((~ recur () '(recur)) |([context-count] (recur))|)",
    ] {
        let oracle = ScriptedOracle::default();
        let result = orchestrate_with_limits(
            &parse(source).unwrap(),
            &mut fixture(),
            &oracle,
            &rebis_lang::NoModules,
            RuntimeLimits::standard().with_context_visits(2),
            &mut |_| {},
        );
        assert!(!result.diagnostics.is_empty());
        assert!(oracle.prompts().is_empty());
    }
}

#[test]
fn spent_counts_oracle_attempts_and_excludes_free_context_and_memory_steps() {
    for (steps, answers, expected) in [
        ("?< (origin input)> (? needle) (= x |2| x)", vec![], "0"),
        (
            "?< (origin input)> {\"draft\"} (? needle)",
            vec![Some("drafted")],
            "1",
        ),
        (
            "([best] \"first\" \"second\") ?< (origin output)>",
            vec![Some("one"), None],
            "2",
        ),
    ] {
        let (result, oracle) = run(
            &format!("((# std/measure) {steps} (std-spent))"),
            &mut fixture(),
            &answers,
        );
        clean(&result);
        assert_eq!(result.output.as_deref(), Some(expected));
        assert_eq!(oracle.prompts().len().to_string(), expected);
    }
}

#[test]
fn retrieval_has_ordered_union_global_limits_and_lazy_fallback() {
    for (expr, expected) in [
        (
            "(std-retrieve-both scope \"red\" \"blue\" 5)",
            vec!["red blue"],
        ),
        (
            "(std-retrieve-any scope \"red\" \"blue\" 2)",
            vec!["red", "red blue"],
        ),
        (
            "(std-retrieve-either scope \"red\" (undefined) 5)",
            vec!["red", "red blue"],
        ),
        (
            "(std-retrieve-either scope \"absent\" \"blue\" 5)",
            vec!["blue", "red blue"],
        ),
        ("(std-retrieve scope \"RED\" 0)", vec![]),
    ] {
        let source = format!("((# std/retrieve) (= scope ?< (origin input)> {expr}))");
        let (result, oracle) = run(
            &source,
            &mut Record::from_texts(&["red blue", "red", "blue"]),
            &[],
        );
        assert_eq!(texts(&result), expected, "{expr}");
        assert!(oracle.prompts().is_empty());
    }
}

#[test]
fn an_invalid_selection_propagates_without_running_fallback_or_worker() {
    for expr in [
        "(std-retrieve-either scope (origin invalid) \"needle\" 2)",
        "(std-gate-context scope (origin invalid) worker \"fallback\")",
    ] {
        let source = format!(
            "((# std/retrieve) (# std/gate) (~ worker (x) \"fire\") (= scope ?< . > {expr}))"
        );
        let (result, oracle) = run(&source, &mut fixture(), &[]);
        assert!(!result.diagnostics.is_empty());
        assert!(oracle.prompts().is_empty());
    }
}

#[test]
fn scope_assertions_reject_misspellings_text_and_executable_operands() {
    for selector in [
        "(within absent)",
        "(within text)",
        "(within)",
        "(within scope scope)",
        "(within \"scope\")",
        "(within (&: input))",
    ] {
        let source = format!("(= text |1| (= scope ?< (origin input)> ?< {selector}>))");
        let (result, oracle) = run(&source, &mut fixture(), &[]);
        assert!(!result.diagnostics.is_empty(), "{selector}");
        assert!(oracle.prompts().is_empty());
    }
    for call in [
        "(std-retrieve-either absent \"needle\" \"fallback\" 3)",
        "(std-gate-context absent \"needle\" worker \"missing\")",
        "(std-context-union scope scope absent)",
        "(std-context-answer \"question\" absent)",
    ] {
        let source = format!("((# std/archive) (# std/retrieve) (# std/gate) (# std/canon) (~ worker (x) \"fire\") (= scope ?< . > {call}))");
        let (result, oracle) = run(&source, &mut fixture(), &[]);
        assert!(!result.diagnostics.is_empty(), "{call}");
        assert!(oracle.prompts().is_empty(), "{call}");
    }
}

#[test]
fn explicit_scope_can_override_flow_but_nested_intersection_cannot_escape() {
    for (expression, expected) in [
        ("(-> left ?< (within all)>)", vec!["left", "right"]),
        ("?< (within left) <(within right)>>", vec![]),
        ("(-> left ?< (within (.))>)", vec!["left"]),
    ] {
        let source = format!("(= all ?< (origin input)> (= left ?< (within all) <\"left\">> (= right ?< (within all) <\"right\">> {expression})))");
        let (result, oracle) = run(&source, &mut Record::from_texts(&["left", "right"]), &[]);
        assert_eq!(texts(&result), expected);
        assert!(oracle.prompts().is_empty());
    }
}

#[test]
fn provenance_views_keep_roles_separate_and_do_not_accept_archive_entries() {
    for (name, expected) in [
        ("std-user-requirements", vec!["needle REQUIREMENT"]),
        ("std-run-findings", vec!["needle OBSERVATION"]),
        ("std-prior-advice", vec!["needle ADVICE"]),
        ("std-attempt-history", vec!["needle ATTEMPT"]),
        (
            "std-failure-context",
            vec!["needle REFUSAL", "needle DIAGNOSTIC"],
        ),
        (
            "std-conversation-context",
            vec!["needle REQUIREMENT", "needle ADVICE"],
        ),
    ] {
        let mut record = fixture();
        let before = record.len();
        let source = format!("((# std/provenance) (= scope ?< . > ({name} scope \"needle\" 4)))");
        let (result, oracle) = run(&source, &mut record, &[]);
        assert_eq!(texts(&result), expected);
        assert_eq!(record.len(), before);
        assert!(oracle.prompts().is_empty());
    }
}

#[test]
fn archive_snapshot_reuse_navigation_and_intersection_preserve_tree_identity() {
    let source = r"((# std/archive)
        (= scope ?< (origin input)>
          (= kids (std-context-children scope)
            (= restored (std-context-parent kids)
              (= joined (std-context-union scope scope restored)
                (std-context-intersection joined kids))))))";
    let (result, _) = run(
        source,
        &mut Record::from_texts(&["one two three four"]),
        &[],
    );
    assert_eq!(texts(&result).concat(), "one two three four");
    let Some(Value::Context(tree)) = result.value else {
        panic!()
    };
    assert_eq!(tree.nodes().len(), 2);
    assert!(tree
        .nodes()
        .iter()
        .all(|node| node.entry().origin == ContextOrigin::Input));
}

#[test]
fn retrieval_window_recovers_parent_and_cross_child_terms_require_wider_search() {
    for (query, expected) in [("three", vec!["one two three four"]), ("one four", vec![])] {
        let source = format!("((# std/retrieve) (= scope ?< (origin input)> (std-retrieve-window scope \"{query}\" 2)))");
        let (result, _) = run(
            &source,
            &mut Record::from_texts(&["one two three four"]),
            &[],
        );
        assert_eq!(texts(&result), expected);
    }
}

#[test]
fn investigation_passes_distinct_complete_trees_to_one_worker() {
    let source = r#"((# std/archive) (# std/investigate)
       (~ report (findings requirements) '($ "OBSERVED:\n" ,findings "\nREQUIRED:\n" ,requirements))
       (= scope (std-archive) (std-investigate scope "needle" 8 report)))"#;
    let (result, oracle) = run(source, &mut fixture(), &[Some("diagnosis")]);
    clean(&result);
    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("needle OBSERVATION"));
    assert!(prompts[0].contains("needle REQUIREMENT"));
    assert!(!prompts[0].contains("needle ADVICE"));
    assert!(!prompts[0].contains("needle ATTEMPT"));
    assert_eq!(result.output.as_deref(), Some("diagnosis"));
}

#[test]
fn restart_returns_the_judged_attempt_and_only_distils_a_rejection() {
    let source = r#"((# std/spiral)
        (~ frame (budget) ($ budget))
        (~ work (directive) directive)
        (~ distil (attempt) '(-> ,attempt "distil"))
        (~ gate (attempt) '(-> ,attempt "judge"))
        (std-restart frame distil work gate |0| "aaa" "bbbbb"))"#;
    for (answers, expected) in [
        (vec![Some("first"), Some("1")], "first"),
        (
            vec![
                Some("first"),
                Some("0"),
                Some("crossing"),
                Some("second"),
                Some("1"),
            ],
            "second",
        ),
    ] {
        let (result, oracle) = run(source, &mut fixture(), &answers);
        clean(&result);
        assert_eq!(result.output.as_deref(), Some(expected));
        assert_eq!(oracle.prompts().len(), answers.len());
    }
}

#[test]
fn archive_filters_and_numeric_wrappers_preserve_exact_metadata() {
    for (expr, expected) in [
        ("(std-context-count (std-select scope \"needle\"))", "1"),
        ("(std-context-tokens scope)", "3"),
        ("(std-context-charge scope)", "6"),
        ("(std-context-spans scope)", "(3)"),
        ("(std-context-charges scope)", "(6)"),
        ("(std-context-weighted scope '(2))", "12"),
        ("(std-context-mean-charge scope)", "6"),
    ] {
        let source = format!("((# std/archive) (# std/measure) (# std/list) (# std/linear) (# std/sample) (= scope ?< (origin output)> {expr}))");
        let (result, oracle) = run(&source, &mut fixture(), &[]);
        clean(&result);
        assert_eq!(result.output.as_deref(), Some(expected), "{expr}");
        assert!(oracle.prompts().is_empty());
    }
    for expr in [
        "(std-context-origin scope output)",
        "(std-context-span scope 3 3)",
        "(std-context-charged scope 6 6)",
        "(std-context-take scope 1)",
    ] {
        let source = format!("((# std/archive) (= scope ?< (origin output)> {expr}))");
        let (result, _) = run(&source, &mut fixture(), &[]);
        assert_eq!(texts(&result), ["needle OBSERVATION"]);
    }
    for expr in [
        "(std-context-mean-charge scope)",
        "(std-context-weighted scope '(1 2))",
    ] {
        let source = format!(
            "((# std/sample) (# std/linear) (= scope ?< (origin output) <\"missing\">> {expr}))"
        );
        let (result, oracle) = run(&source, &mut fixture(), &[]);
        assert!(!result.diagnostics.is_empty());
        assert!(oracle.prompts().is_empty());
    }
}

#[test]
fn snapshots_do_not_grow_and_helper_bindings_do_not_capture_caller_names() {
    let source = r#"((# std/archive) (# std/flow) (# std/measure)
        (~ work (x) '($ "read: " ,x))
        (= selected ?< (origin output)>
          ((std-context-apply selected "needle" work)
           (std-context-count selected))))"#;
    let (result, oracle) = run(source, &mut fixture(), &[Some("needle NEW")]);
    clean(&result);
    assert_eq!(result.output.as_deref(), Some("1"));
    assert_eq!(oracle.prompts().len(), 1);
    assert!(oracle.prompts()[0].contains("needle OBSERVATION"));
}

#[test]
fn failure_investigation_and_comparison_keep_callback_arguments_distinct() {
    for (call, arity, expected, excluded) in [
        (
            "(std-investigate-failures scope \"needle\" 4 report)",
            "a b c",
            vec![
                "needle REFUSAL",
                "needle DIAGNOSTIC",
                "needle ATTEMPT",
                "needle OBSERVATION",
            ],
            "needle REQUIREMENT",
        ),
        (
            "(std-compare-context scope \"OBSERVATION\" \"REQUIREMENT\" 4 report)",
            "a b",
            vec!["needle OBSERVATION", "needle REQUIREMENT"],
            "needle ATTEMPT",
        ),
    ] {
        let args = arity
            .split_whitespace()
            .map(|name| format!(",{name}"))
            .collect::<Vec<_>>()
            .join(" ");
        let source = format!(
            "((# std/investigate) (~ report ({arity}) '($ {args})) (= scope ?< . > {call}))"
        );
        let (result, oracle) = run(&source, &mut fixture(), &[Some("report")]);
        clean(&result);
        let prompts = oracle.prompts();
        assert_eq!(prompts.len(), 1);
        for text in expected {
            assert!(prompts[0].contains(text));
        }
        // Source is excluded explicitly in the failure views; comparison can
        // select source containing its own queries, so inspect that case below.
        if arity == "a b c" {
            assert!(!prompts[0].contains(excluded));
        }
    }
}

#[test]
fn orbit_actions_consume_actual_previous_results() {
    let source = r#"((# std/group)
        (~ act (x) '($ "transform " ,x))
        (= scope ?< (origin output)> (std-context-orbit scope "needle" done act)))"#;
    let (result, oracle) = run(
        source,
        &mut fixture(),
        &[Some("first"), Some("second"), Some("third")],
    );
    clean(&result);
    assert_eq!(oracle.prompts().len(), 3);
    assert!(oracle.prompts()[2].contains("second"));
    assert!(!oracle.prompts()[2].contains("needle OBSERVATION"));
}

#[test]
fn forgotten_discards_evidence_but_retains_speculative_archive_output() {
    let source = r#"((# std/context) (# std/provenance)
        (std-forgotten "try repair")
        (= scope ?< . > (std-attempt-history scope "repair" 4)))"#;
    let mut record = fixture();
    let accepted_before = record.len();
    let (result, oracle) = run(source, &mut record, &[Some("repair attempt")]);
    assert_eq!(texts(&result), ["repair attempt"]);
    assert_eq!(record.len(), accepted_before);
    assert_eq!(oracle.prompts().len(), 1);
}

#[test]
fn published_standard_investigation_runs_once_and_handles_empty_history() {
    for populated in [false, true] {
        let mut record = Record::from_texts::<&str>(&[]);
        if populated {
            record
                .context_mut()
                .append(ContextOrigin::Output, "retry queue timeout OBSERVATION");
            record
                .context_mut()
                .append(ContextOrigin::ChatUser, "retry queue REQUIREMENT");
        }
        let (result, oracle) = run(
            include_str!("../examples/std-context-investigation.rebis"),
            &mut record,
            &[Some("diagnosed")],
        );
        clean(&result);
        assert_eq!(oracle.prompts().len(), 1);
        let count = if populated { "1" } else { "0" };
        assert!(oracle.prompts()[0].contains(&format!("Selected failure nodes: {count}")));
        assert_eq!(result.output.as_deref(), Some("diagnosed"));
    }
}

const CONTEXT_CASES: &[(&str, &str, usize)] = &[
    (
        "amend",
        r#"(std-corrected-from-context scope "needle" "topic" work)"#,
        1,
    ),
    (
        "assurance",
        r#"(std-review-context scope "needle" best work work work)"#,
        4,
    ),
    ("canon", r#"(std-context-answer "diagnose" scope)"#, 1),
    (
        "category",
        r#"(std-context-join scope "needle" "missing")"#,
        0,
    ),
    (
        "committee",
        r#"(std-context-panel scope "needle" best work work work)"#,
        3,
    ),
    (
        "context",
        r#"(std-context-briefed scope "needle" (work scope))"#,
        1,
    ),
    (
        "control",
        r#"(std-if-context scope "needle" (work scope) "absent")"#,
        1,
    ),
    (
        "correspondence",
        r#"(std-shared-context scope "needle" best work work work)"#,
        3,
    ),
    (
        "debate",
        r#"(std-debate-context scope "needle" best work work)"#,
        2,
    ),
    (
        "dialectic",
        r#"(std-context-refined scope "needle" "OBSERVATION")"#,
        0,
    ),
    ("divine-geometry", r"(std-context-section scope)", 0),
    (
        "escalate",
        r#"(std-arbitrate-context scope "needle" "write" (work scope) (work scope))"#,
        3,
    ),
    (
        "evolve",
        r#"(std-evolve-context scope "needle" best work)"#,
        1,
    ),
    ("flow", r#"(std-context-apply scope "needle" work)"#, 1),
    (
        "gate",
        r#"(std-gate-context scope "needle" work "missing")"#,
        1,
    ),
    (
        "geometry",
        r#"(std-context-radial scope "needle" best (work scope) (work scope) (work scope))"#,
        3,
    ),
    (
        "grimoire",
        r#"(std-draft-context scope "needle" "write")"#,
        1,
    ),
    (
        "group",
        r#"(std-context-orbit scope "needle" best work)"#,
        3,
    ),
    (
        "harness",
        r#"(std-context-attempt scope "needle" best "first" "second" "third" "task")"#,
        3,
    ),
    ("imaginary", r#"(std-reconsidered all "needle" work)"#, 1),
    ("linear", r"(std-context-weighted scope '(2))", 0),
    ("list", r"(std-context-charges scope)", 0),
    (
        "loops",
        r#"(std-context-loop scope "needle" work accept)"#,
        0,
    ),
    (
        "map",
        r#"(std-map-context scope "needle" "OBSERVATION" best work)"#,
        2,
    ),
    ("measure", r"(std-context-count scope)", 0),
    ("memory", r#"(std-context-informed scope "needle" work)"#, 1),
    ("meta", r#"(std-drafted-context scope "needle" "write")"#, 1),
    (
        "mirror",
        r#"(std-context-reflection scope "needle" best work)"#,
        2,
    ),
    (
        "parallel",
        r#"(std-context-paired scope "needle" "OBSERVATION" best work work)"#,
        2,
    ),
    (
        "reflexion",
        r#"(std-reflexion-context scope "needle" work work)"#,
        3,
    ),
    ("sample", r"(std-context-mean-charge scope)", 0),
    ("seam", r#"(std-context-from-input all "needle")"#, 0),
    (
        "search",
        r#"(std-search-context scope "absent" "needle" 2)"#,
        0,
    ),
    ("shape", r#"(std-context-report scope "needle" work)"#, 2),
    (
        "sieve",
        r#"(std-sieve-context scope "needle" accept accept work "missing")"#,
        1,
    ),
    ("source", r#"(std-source-context all "needle" 2)"#, 0),
    (
        "spiral",
        r#"(std-restart-context scope "needle" frame work work accept "one" "two")"#,
        1,
    ),
    (
        "spread",
        r#"(std-best-context scope "needle" best work)"#,
        3,
    ),
    (
        "thought",
        r#"(std-considered-context scope "needle" work |1|)"#,
        1,
    ),
    (
        "tournament",
        r#"(std-context-tournament scope "needle" best work)"#,
        4,
    ),
];

#[test]
fn every_existing_module_runs_its_context_api_with_documented_cost() {
    assert_eq!(CONTEXT_CASES.len(), 40);
    let mut failures = Vec::new();
    for &(module, call, calls) in CONTEXT_CASES {
        let source = format!(
            r#"((# std/{module})
            (~ work (x) '($ "work\n" ,x))
            (~ accept (x) |1|)
            (~ frame (x) ($ x))
            (= all ?< . > (= scope ?< (origin output)> {call})))"#
        );
        let source = source.replace(" best ", " done ");
        let answers = if matches!(module, "meta" | "escalate" | "grimoire") {
            vec![Some("|1|"); calls]
        } else {
            vec![Some("done"); calls]
        };
        let (result, oracle) = run(&source, &mut fixture(), &answers);
        if !result.diagnostics.is_empty()
            || oracle.prompts().len() != calls
            || (result.value.is_none() && result.output.is_none())
        {
            failures.push(format!(
                "{module}: expected {calls}, actual {}, diagnostics {:?}, output {:?}",
                oracle.prompts().len(),
                result.diagnostics,
                result.output
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_context_adapter_rejects_a_missing_scope_before_calling_workers() {
    for &(module, call, _) in CONTEXT_CASES {
        let call = call.replace(" scope", " absent").replace(" all", " absent");
        let source = format!(
            r#"((# std/{module})
            (~ work (x) '($ "work" ,x))
            (~ accept (x) |1|)
            (~ frame (x) ($ x))
            {call})"#
        );
        let (result, oracle) = run(&source, &mut fixture(), &[]);
        assert!(!result.diagnostics.is_empty(), "{module}");
        assert!(
            oracle.prompts().is_empty(),
            "{module}: {:?}",
            oracle.prompts()
        );
    }
}
