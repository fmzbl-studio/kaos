//! Structural context execution, with deterministic oracles and no network.
mod support;

use rebis_lang::{
    format, orchestrate, orchestrate_with_limits, parse, pretty_format, tokens, ContextBudget,
    ContextOrigin, ContextSelection, ContextTree, Record, RuntimeLimits, TokenKind, Value,
};
use support::{empty_record, MemoryModules, ScriptedOracle};

fn select(source: &str, record: &mut Record) -> ContextSelection {
    let oracle = ScriptedOracle::default();
    let result = orchestrate(&parse(source).unwrap(), record, &oracle);
    assert!(
        result.diagnostics.is_empty(),
        "{source}: {:?}",
        result.diagnostics
    );
    assert!(oracle.prompts().is_empty());
    match result.value.unwrap() {
        Value::Context(selection) => *selection,
        other => panic!("tree became {other:?}"),
    }
}

#[test]
fn angle_syntax_is_lossless_and_round_trips_at_every_boundary() {
    for source in [
        r#"?< "asd" <"fgh">>"#,
        r#"?< (origin input) <"asd" <"fgh">> <"other">>"#,
        r#"(= held ?< "asd" <"fgh">> (-> held ?< (children) >))"#,
        r#"'(?< "asd" <"fgh">>)"#,
        r#"($ "selection=" ?< "asd" <"fgh">>)"#,
        r#"?< ($ "literal <> >< -> <- " "😺") <"a > b">>"#,
        "?< \"asd\" ; > is a comment here\n <\"fgh\">>",
    ] {
        let parsed = parse(source).unwrap();
        assert_eq!(parse(&format(&parsed)).unwrap(), parsed);
        assert_eq!(parse(&pretty_format(&parsed)).unwrap(), parsed);
        let rebuilt: String = tokens(source)
            .iter()
            .map(|token| &source[token.start..token.end])
            .collect();
        assert_eq!(rebuilt, source);
    }
    let kinds: Vec<_> = tokens(r#"?<"a"<"b">>"#)
        .iter()
        .map(|token| token.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            TokenKind::ContextSelect,
            TokenKind::Prompt,
            TokenKind::ContextAngle,
            TokenKind::Prompt,
            TokenKind::ContextAngle,
            TokenKind::ContextAngle
        ]
    );
    for source in [
        r#"(-> "a" "b")"#,
        r#"(<- "a" "b")"#,
        "<>",
        r#"(>< "write")"#,
        r#"(<-> "think")"#,
        r#"(>-< "answer")"#,
        "([>] 1 2)",
    ] {
        assert!(parse(source).is_ok(), "existing syntax changed: {source}");
    }
}

#[test]
fn malformed_delimiters_and_depth_are_rejected() {
    for source in [
        "?<",
        "?< >",
        "?< <a>>",
        "?< a",
        "?< a <b>",
        "?< a b>",
        "?<a>>",
        "?<a<b>>>",
        "(?< a)",
        "?< (a >",
        "?< a <>>",
        "?< a <b> c>",
    ] {
        assert!(parse(source).is_err(), "accepted {source}");
    }
    let deep = format!("?< a {}b{}>", "< a ".repeat(200), ">".repeat(200));
    assert!(parse(&deep).is_err());
}

#[test]
fn nested_queries_refine_within_selected_entries() {
    let mut record = Record::from_texts(&["asd fgh kept", "asd other", "fgh unrelated"]);
    let value = select(r#"?< (origin input) <"asd" <"fgh">>>"#, &mut record);
    assert_eq!(value.nodes().len(), 1);
    assert_eq!(value.nodes()[0].text(), "asd fgh kept");
    assert_eq!(value.nodes()[0].tokens()[0].charge, 2);
    assert_eq!(record.len(), 3);
    assert!(value.nodes()[0].capacity() >= value.nodes()[0].len());
}

#[test]
fn siblings_are_an_ordered_union_without_duplicate_nodes() {
    let mut record = Record::from_texts(&["alpha", "beta", "gamma"]);
    let value = select(
        r#"?< (origin input) <"alpha"> <"beta"> <"alpha">>"#,
        &mut record,
    );
    let texts: Vec<_> = value
        .nodes()
        .iter()
        .map(rebis_lang::ContextSlice::text)
        .collect();
    assert_eq!(texts, ["alpha", "beta"]);
}

#[test]
fn fibonacci_navigation_preserves_charge_and_returns_to_the_parent() {
    let mut tree = ContextTree::default();
    tree.append(ContextOrigin::Output, "one two three four five six seven");
    let mut budget = ContextBudget::new(10_000);
    let root = ContextSelection::all(&tree, &mut budget).unwrap();
    assert_eq!(root.nodes()[0].capacity(), 13);
    let children = root.children(&mut budget).unwrap();
    assert_eq!(
        children
            .nodes()
            .iter()
            .map(rebis_lang::ContextSlice::capacity)
            .collect::<Vec<_>>(),
        [8, 5]
    );
    assert_eq!(
        children
            .nodes()
            .iter()
            .map(rebis_lang::ContextSlice::len)
            .sum::<usize>(),
        root.nodes()[0].len()
    );
    assert_eq!(
        children
            .nodes()
            .iter()
            .map(rebis_lang::ContextSlice::charge)
            .sum::<u64>(),
        root.nodes()[0].charge()
    );
    assert_eq!(children.parents(&mut budget).unwrap(), root);
    assert_eq!(
        root.parents(&mut budget).unwrap(),
        root,
        "parent cannot cross an entry"
    );
}

#[test]
fn language_navigation_and_charge_span_origin_filters_are_structural() {
    let mut record = Record::from_texts(&["one two three four five six seven"]);
    let value = select(
        "?< (origin input) <(children) <(span 5 5) <(charge 6 6)>>>>",
        &mut record,
    );
    assert_eq!(value.nodes().len(), 1);
    assert_eq!(value.nodes()[0].capacity(), 5);
    assert_eq!(value.nodes()[0].text(), "five six seven");
    let parent = select("?< (origin input) <(children) <(parent)>>>", &mut record);
    assert_eq!(parent.nodes().len(), 1);
    assert_eq!(parent.nodes()[0].capacity(), 13);
}

#[test]
fn bindings_and_arrow_identity_carry_tree_values_without_flattening() {
    let mut record = Record::from_texts(&["asd fgh", "asd other"]);
    let source = r#"(= held ?< (origin input) <"asd">> (-> held ?< "fgh"> (.)))"#;
    let selected = select(source, &mut record);
    assert_eq!(selected.nodes().len(), 1);
    assert_eq!(selected.nodes()[0].text(), "asd fgh");
    let empty = select(
        r#"(= held ?< (origin input) <"missing">> held)"#,
        &mut record,
    );
    assert!(
        empty.is_empty(),
        "an empty context is a typed value, not an unbound name"
    );
}

#[test]
fn macros_can_build_nested_selections_and_pure_selectors() {
    let mut record = Record::from_texts(&["asd fgh", "asd other"]);
    let source = r#"(~ narrow (q) '?< (origin input) <"asd" <,q>>>) (narrow "fgh")"#;
    assert_eq!(select(source, &mut record).nodes().len(), 1);
    let source = "(~ descend () '(children)) ?< (origin input) <(descend)>>";
    assert!(!select(source, &mut record).is_empty());
}

#[test]
fn provider_rendering_is_bounded_but_the_tree_value_retains_every_token() {
    let text = format!(
        "{} needle café {}",
        "prefix ".repeat(3000),
        "尾 ".repeat(3000)
    );
    let mut record = Record::from_texts(&[&text]);
    let value = select(r#"?< (origin input) <"needle">>"#, &mut record);
    assert_eq!(value.nodes()[0].text(), text);
    for budget in 0..200 {
        assert!(value.render(budget).len() <= budget);
    }
    assert!(value.render(1597).contains("needle"));
    let oracle = ScriptedOracle::answers(&[Some("done")]);
    let result = orchestrate(
        &parse(r#"($ "use " ?< (origin input) <"needle">>)"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(result.diagnostics.is_empty());
    assert_eq!(oracle.prompts().len(), 1);
    assert!(oracle.prompts()[0].contains("needle"));
    assert!(oracle.prompts()[0].len() <= 1601);
}

#[test]
fn held_selections_are_stable_after_append_and_runtime_drop() {
    let mut record = Record::from_texts(&["old snapshot"]);
    let value = select("?< (origin input) >", &mut record);
    let snapshot = value.clone();
    record.append_text("new unrelated input");
    drop(record);
    assert_eq!(value, snapshot);
    assert_eq!(value.nodes()[0].text(), "old snapshot");
}

#[test]
fn invalid_operations_and_exhausted_budgets_fail_without_model_calls() {
    let oracle = ScriptedOracle::default();
    for source in [
        "?< (children 1)>",
        "?< (charge 3 2)>",
        "?< (span -1 4)>",
        "?< (origin invented)>",
        "?< (&)>",
        r#"?< (&: "private")>"#,
    ] {
        let result = orchestrate(&parse(source).unwrap(), &mut empty_record(), &oracle);
        assert!(!result.diagnostics.is_empty(), "{source}");
        assert!(result.value.is_none());
    }
    let mut record = Record::from_texts(&["asd fgh"]);
    let result = orchestrate_with_limits(
        &parse(r#"?< "asd" <"fgh">>"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard().with_context_visits(1),
        &mut |_| {},
    );
    assert!(result.value.is_none());
    assert!(result
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.to_string().contains("context traversal limit")));
    assert!(oracle.prompts().is_empty());
}

#[test]
fn zero_model_budget_allows_structural_work() {
    let mut record = Record::from_texts(&["asd fgh"]);
    let result = orchestrate_with_limits(
        &parse(r#"?< (origin input) <"asd" <"fgh">>>"#).unwrap(),
        &mut record,
        &ScriptedOracle::default(),
        &MemoryModules::default(),
        RuntimeLimits::standard().with_model_calls(0),
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty());
    assert!(result.value.unwrap().as_context().is_some());
}

#[test]
fn structural_values_do_not_shadow_square_reports() {
    let mut record = Record::from_texts(&["asd fgh"]);
    let oracle = ScriptedOracle::answers(&[Some("branch answer")]);
    let result = orchestrate(
        &parse(r#"(-> ?< (origin input)> ([(.)] "branch"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(result.diagnostics.is_empty());
    assert!(matches!(result.value, Some(Value::Text(_))));
    assert!(result.output.unwrap().contains("branch answer"));
    assert_eq!(oracle.prompts().len(), 1);
}

#[test]
fn higher_order_construction_and_refusals_preserve_structural_values() {
    let mut record = Record::from_texts(&["asd fgh"]);
    let selected = select(
        r#"(operate "?<>" (origin input) ?<"asd" <"fgh">>)"#,
        &mut record,
    );
    assert_eq!(selected.nodes().len(), 1);
    let oracle = ScriptedOracle::answers(&[None]);
    let result = orchestrate(
        &parse(r#"(-> ?< (origin input)> "refused") ?< (origin refusal)>"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(result.diagnostics.is_empty());
    assert!(result.value.unwrap().as_context().is_some());
    assert_eq!(oracle.prompts().len(), 1);
    assert_eq!(record.len(), 1);
}

#[test]
fn selectors_never_touch_the_host_inlet() {
    struct NoInput;
    impl rebis_lang::Inlet for NoInput {
        fn ask(&self, _: Option<&str>) -> Option<rebis_lang::Received> {
            panic!("query asked for input")
        }
        fn load(&self, _: &str) -> Option<rebis_lang::Received> {
            panic!("query loaded a file")
        }
    }
    for source in ["?< (&)>", r#"?< (&: "file")>"#, r#"?< ($ "prefix" (&))>"#] {
        let result = rebis_lang::orchestrate_with_inlet(
            &parse(source).unwrap(),
            &mut empty_record(),
            &ScriptedOracle::default(),
            &MemoryModules::default(),
            &NoInput,
            RuntimeLimits::standard(),
            &mut |_| {},
        );
        assert!(result.value.is_none());
        assert!(!result.diagnostics.is_empty());
    }
}

#[test]
fn indexed_matches_and_bound_intersections_keep_entry_identity() {
    let mut record = empty_record();
    record
        .context_mut()
        .append_charged(ContextOrigin::ChatUser, "café 東京", 0);
    record
        .context_mut()
        .append_charged(ContextOrigin::ChatAssistant, "café 東京", 3);
    let mut budget = ContextBudget::new(1000);
    let value = ContextSelection::all(record.context(), &mut budget)
        .unwrap()
        .matching("CAFÉ 東京", &mut budget)
        .unwrap();
    assert_eq!(value.nodes().len(), 2);
    assert_eq!(
        value.nodes()[0].entry().origin,
        ContextOrigin::ChatAssistant
    );
    assert_eq!(value.nodes()[1].charge(), 0);
    let selected = select(
        "(= held ?< (origin chat-user)> ?< (origin chat-assistant) <held>>)",
        &mut record,
    );
    assert!(
        selected.is_empty(),
        "same text in different entries is not the same node"
    );
    let mut tree = ContextTree::default();
    tree.extend(record.context());
    let mut budget = ContextBudget::new(1000);
    let all = ContextSelection::all(&tree, &mut budget).unwrap();
    let children = all.children(&mut budget).unwrap();
    assert_eq!(all.intersection(&children, &mut budget).unwrap(), children);
}

#[test]
fn oversized_selections_fail_instead_of_dropping_entries() {
    let mut tree = ContextTree::default();
    for _ in 0..=rebis_lang::MAX_CONTEXT_SELECTIONS {
        tree.append(ContextOrigin::Input, "x");
    }
    let error = ContextSelection::all(&tree, &mut ContextBudget::new(1_000_000)).unwrap_err();
    assert!(error.contains("context selection limit"));
}

#[test]
fn parallel_context_selections_keep_branch_snapshots_and_do_not_add_evidence() {
    struct Answers;
    impl rebis_lang::Oracle for Answers {
        fn fire(&self, prompt: &str) -> Option<String> {
            match prompt {
                "left" => Some("leftsecret".into()),
                "right" => Some("rightsecret".into()),
                _ => panic!("unexpected model call: {prompt}"),
            }
        }
    }
    struct Modules;
    impl rebis_lang::ModuleResolver for Modules {
        fn resolve(&self, _: &rebis_lang::ModuleName) -> Result<Option<String>, String> {
            Ok(None)
        }
    }
    let mut record = empty_record();
    let result = rebis_lang::orchestrate_parallel(
        &parse(r#"([judge] ("left" ?< (origin output) <"rightsecret">>) ("right" ?< (origin output) <"leftsecret">>)) ?< (origin output)>"#).unwrap(),
        &mut record, &Answers, &Modules,
        RuntimeLimits::standard(), &mut |_| {},
    );
    assert!(result.diagnostics.is_empty());
    let selections: Vec<_> = result
        .firings
        .iter()
        .filter(|firing| firing.agent.starts_with("?<>"))
        .collect();
    assert_eq!(selections.len(), 3);
    assert!(selections[0]
        .answer
        .as_deref()
        .unwrap_or_default()
        .is_empty());
    assert!(selections[1]
        .answer
        .as_deref()
        .unwrap_or_default()
        .is_empty());
    let value = result.value.unwrap();
    let selected: Vec<_> = value
        .as_context()
        .unwrap()
        .nodes()
        .iter()
        .map(rebis_lang::ContextSlice::text)
        .collect();
    assert_eq!(selected, ["leftsecret", "rightsecret"]);
    assert_eq!(record.len(), 2);
}

#[test]
fn embedded_recovery_preserves_the_context_root_and_literal_delimiters() {
    for source in [
        r#"?< (origin input) <"asd" <"fgh">>>"#,
        r#"?< ($ "a > b" " <c") <(children)>>"#,
        "?< \"asd\" ; > ignored\n <\"fgh\">>",
    ] {
        let reply = format!("Here is the selection:\n```rebis\n{source}\n```\nEnd.");
        assert_eq!(
            rebis_lang::parse_embedded(&reply),
            Some(parse(source).unwrap())
        );
    }
    assert!(rebis_lang::parse_embedded("?< \"unclosed\"").is_none());
}

#[test]
fn default_generation_guidance_teaches_the_structural_context_operator() {
    let oracle = ScriptedOracle::answers(&[Some("?< (origin input)> ")]);
    let result = orchestrate(
        &parse(r#"(>< "Select the input archive.")"#).unwrap(),
        &mut Record::from_texts(&["retained input"]),
        &oracle,
    );
    assert!(result.diagnostics.is_empty());
    assert!(result.value.unwrap().as_context().is_some());
    let prompt = &oracle.prompts()[0];
    assert!(prompt.contains("?< selector <refinement>"));
    assert!(prompt.contains("without model calls"));
}

#[test]
fn published_investigation_uses_archived_origins_and_one_model_call() {
    let mut record = empty_record();
    for (origin, text) in [
        (
            ContextOrigin::ChatUser,
            "retry must preserve order and avoid data loss",
        ),
        (
            ContextOrigin::Output,
            "retry queue timeout duplicate observed",
        ),
        (
            ContextOrigin::ChatAssistant,
            "retry queue duplicate previously suggested",
        ),
        (ContextOrigin::Input, "retry queue timeout UNRELATED_INPUT"),
    ] {
        record.context_mut().append(origin, text);
    }
    let oracle = ScriptedOracle::answers(&[Some("fixture diagnosis")]);
    let result = orchestrate(
        &parse(include_str!("../examples/context-investigation.rebis")).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.output.as_deref(), Some("fixture diagnosis"));
    let prompts = oracle.prompts();
    assert_eq!(prompts.len(), 1);
    for expected in [
        "avoid data loss",
        "timeout",
        "duplicate",
        "[output #",
        "[chat-user #",
    ] {
        assert!(
            prompts[0].contains(expected),
            "missing {expected}: {}",
            prompts[0]
        );
    }
    assert!(!prompts[0].contains("UNRELATED_INPUT"));
    assert!(!prompts[0].contains("[source #"));
}
