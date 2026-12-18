//! Offline charged-context and operator dry runs. No live providers.
mod support;

use rebis_lang::{
    format, orchestrate, orchestrate_parallel, orchestrate_with_limits, parse, pretty_format,
    ContextNode, ContextOrigin as Origin, ContextTree, Expr, ModuleName, ModuleResolver, Oracle,
    Record, RuntimeLimits, TokenKind,
};
use support::{empty_record, MemoryModules, ScriptedOracle};

#[test]
fn lossless_unicode_and_zero_charge_are_searchable() {
    let original = "  café\t東京\r\n(?~ \"a_b\") 👁\u{301}\n";
    let mut tree = ContextTree::default();
    tree.append_charged(Origin::ChatUser, original, 0);
    let entry = &tree.entries()[0];
    assert_eq!(entry.text(), original);
    for token in &entry.tokens {
        assert_eq!(&original[token.start..token.end], token.text);
        assert_eq!(token.charge, 0);
    }
    assert_eq!(tree.search("CAFÉ 東京", 8).len(), 1);
    assert_eq!(tree.search("?~", 8).len(), 1);
    assert!(tree.search("cafe", 8).is_empty());
    assert!(tree.search(" \n", 8).is_empty());
    assert!(tree.search("café", 0).is_empty());
}

fn validate(node: &ContextNode, fib: &[usize]) -> (usize, u64) {
    let index = fib.iter().position(|&n| n == node.capacity).unwrap();
    assert!(node.len <= node.capacity);
    if index == 0 {
        assert_eq!(node.len, 1);
        assert!(node.left.is_none() && node.right.is_none());
        return (node.len, node.charge);
    }
    let left = node.left.as_ref().unwrap();
    assert_eq!(left.capacity, fib[index - 1]);
    let (mut len, mut charge) = validate(left, fib);
    if let Some(right) = &node.right {
        assert_eq!(left.len, left.capacity);
        assert_eq!(right.capacity, fib[index.saturating_sub(2)]);
        let (rlen, rcharge) = validate(right, fib);
        len += rlen;
        charge += rcharge;
    }
    assert_eq!((node.len, node.charge), (len, charge));
    (len, charge)
}

#[test]
fn fibonacci_lengths_charges_and_snapshot_isolation() {
    let fib = [1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377, 610, 987];
    let mut tree = ContextTree::default();
    assert!(tree.root().is_none());
    for i in 0..250 {
        tree.append(Origin::Output, &format!("word{i} "));
        assert_eq!(
            validate(tree.root().unwrap(), &fib),
            ((i + 1) * 2, (i as u64 + 1) * 3)
        );
    }
    let mut branch = tree.clone();
    branch.append(Origin::Output, "exclusive branch finding");
    assert!(tree.search("exclusive", 8).is_empty());
    assert_eq!(branch.search("exclusive", 8).len(), 1);
}

#[test]
fn tree_search_matches_a_linear_reference_across_boundaries() {
    let mut tree = ContextTree::default();
    let mut expected = Vec::new();
    for id in 0..610 {
        let text = format!(
            "{} common marker{}",
            if id % 13 == 0 { "needle" } else { "hay" },
            id
        );
        tree.append_charged(Origin::Output, &text, u32::try_from(id % 5).unwrap());
        if id % 13 == 0 {
            expected.push((id, (id % 5 * 2) as u64));
        }
    }
    expected.sort_by(|(a, ac), (b, bc)| bc.cmp(ac).then_with(|| b.cmp(a)));
    let actual: Vec<_> = tree
        .search("NEEDLE common", 1000)
        .iter()
        .map(|hit| (hit.entry, hit.charge))
        .collect();
    assert_eq!(actual, expected);
    assert!(tree.search("needle missing", 1000).is_empty());
}

#[test]
fn old_output_is_found_and_result_budget_is_strict() {
    let mut tree = ContextTree::default();
    tree.append(
        Origin::Output,
        &format!(
            "{} unique café 東京 {}",
            "older ".repeat(5000),
            "尾 ".repeat(500)
        ),
    );
    for _ in 0..100 {
        tree.append(Origin::ChatUser, "new unrelated turn");
    }
    let hit = tree.search("unique", 8).remove(0);
    assert!(hit.text.contains("unique"));
    assert!(hit.start > 20_000);
    for budget in 0..300 {
        let text = tree.search_text("unique", 8, budget);
        assert!(text.len() <= budget, "budget {budget}, got {}", text.len());
    }
    tree.append(
        Origin::Output,
        &format!("{}prefixmatch", " ".repeat(20_000)),
    );
    assert!(tree
        .search_text("prefixmatch", 8, 1597)
        .contains("prefixmatch"));
}

#[test]
fn search_obeys_nesting_and_dynamic_arity_limits() {
    let too_deep = format!("{}\"topic\"{}", "(?~ ".repeat(200), ")".repeat(200));
    assert!(parse(&too_deep).is_err());
    let too_large = format!("(?~ \"{}\")", "x".repeat(rebis_lang::MAX_SOURCE_BYTES));
    assert!(parse(&too_large).is_err());
    let oracle = ScriptedOracle::default();
    for source in [r#"(operate "?~")"#, r#"(operate "?~" "a" "b")"#] {
        let run = orchestrate(&parse(source).unwrap(), &mut empty_record(), &oracle);
        assert_eq!(run.diagnostics.len(), 1);
        assert!(run.output.is_none());
    }
    assert!(oracle.prompts().is_empty());
}

#[test]
fn canonical_nested_syntax_and_malformed_arity() {
    for source in [
        r#"(?~ "queue")"#,
        r#"($ "found: " (?~ ($ "queue " "retry")))"#,
        r"(= topic '(queue) (?~ topic))",
        r#"'(?~ "queue")"#,
        r#"(operate "?~" "queue")"#,
        r#"{([(?~ "queue")] "a" "b")}"#,
    ] {
        let expression = parse(source).unwrap();
        assert_eq!(parse(&format(&expression)).unwrap(), expression);
        assert_eq!(parse(&pretty_format(&expression)).unwrap(), expression);
        assert_eq!(
            rebis_lang::invert_syntax(&rebis_lang::invert_syntax(&expression)),
            expression
        );
    }
    for source in ["(?~)", "(?~ a b)", "(?~ a", "(? ~ a)"] {
        // The spaced form retains the old flashback grammar, never the new operator.
        if source == "(? ~ a)" {
            assert!(matches!(parse(source).unwrap(), Expr::Flashback(_)));
        } else {
            assert!(parse(source).is_err(), "{source}");
        }
    }
    assert_eq!(rebis_lang::tokens("?~")[0].kind, TokenKind::ContextSearch);
}

#[test]
fn search_reads_source_input_and_output_without_calling_a_model() {
    let oracle = ScriptedOracle::answers(&[Some("cobalt queue retry")]);
    let mut record = Record::from_texts(&["initial cobalt route"]);
    let expression = parse(r#"("produce" (?~ "cobalt"))"#).unwrap();
    record
        .context_mut()
        .append(Origin::Source, &format(&expression));
    let result = orchestrate(&expression, &mut record, &oracle);
    assert_eq!(
        record
            .context()
            .entries()
            .iter()
            .filter(|entry| entry.origin == Origin::Source)
            .count(),
        1
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(oracle.prompts().len(), 1);
    let text = result.output.unwrap();
    assert!(text.starts_with("[output"), "{text}");
    assert!(text.contains("[input") && text.contains("[source"));
    assert_eq!(
        record.len(),
        2,
        "search never appends its answer as evidence"
    );
    assert_eq!(
        record
            .context()
            .entries()
            .iter()
            .filter(|entry| entry.origin == Origin::Output)
            .count(),
        1
    );
}

#[test]
fn search_interpolates_and_works_at_zero_model_budget() {
    let mut record = Record::from_texts(&["rareindigo finding"]);
    let oracle = ScriptedOracle::default();
    let result = orchestrate_with_limits(
        &parse(r#"(?~ "rareindigo")"#).unwrap(),
        &mut record,
        &oracle,
        &MemoryModules::default(),
        RuntimeLimits::standard().with_model_calls(0),
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty());
    assert!(result.output.unwrap().contains("rareindigo finding"));
    assert!(oracle.prompts().is_empty());
    let oracle = ScriptedOracle::answers(&[Some("done")]);
    let result = orchestrate(
        &parse(r#"($ "use " (?~ "rareindigo"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(result.diagnostics.is_empty());
    assert_eq!(oracle.prompts().len(), 1);
    assert!(oracle.prompts()[0].contains("rareindigo finding"));
}

#[test]
fn macros_operate_and_refusal_do_not_turn_search_into_a_call() {
    for source in [
        r#"(~ lookup (q) '(?~ ,q)) (lookup "cobalt")"#,
        r#"(operate "?~" "cobalt")"#,
    ] {
        let mut record = Record::from_texts(&["cobalt artifact"]);
        let oracle = ScriptedOracle::default();
        let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert!(result.output.unwrap().contains("cobalt artifact"));
        assert!(oracle.prompts().is_empty());
    }
    let mut record = empty_record();
    let oracle = ScriptedOracle::results(vec![Err("offline failure".to_string())]);
    let result = orchestrate(
        &parse(r#"("attempt" (?~ "attempt"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts().len(), 1);
    assert_eq!(result.diagnostics.len(), 1);
    assert!(record
        .context()
        .entries()
        .iter()
        .all(|entry| entry.origin != Origin::Output));
    assert!(result.output.unwrap().contains("[prompt"));
    assert_eq!(
        record.context().search("offline failure", 8)[0].origin,
        Origin::Diagnostic
    );
}

#[test]
fn imaginary_and_superseded_outputs_keep_explicit_archive_provenance() {
    let mut record = Record::from_texts(&["cobalt old"]);
    let oracle = ScriptedOracle::answers(&[Some("cobalt imagined"), Some("accepted final")]);
    let result = orchestrate(
        &parse(r#"({"probe" "finish"} (?~ "cobalt"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(result.diagnostics.is_empty());
    assert!(result.output.unwrap().contains("[imagined-output"));
    assert!(!record
        .recall("imagined", 8, 1597)
        .text(&record)
        .contains("cobalt imagined"));
    record.supersede("cobalt", record.len());
    assert!(record
        .context()
        .search_text("cobalt old", 8, 1597)
        .contains("cobalt old"));
}

#[test]
fn nested_speculation_and_refusals_are_not_labelled_accepted() {
    let mut record = empty_record();
    let oracle = ScriptedOracle::answers(&[Some("innerfact"), Some("outerfact"), Some("nothing")]);
    let run = orchestrate(
        &parse(r#"{{"inner"} "outer"} "refuse""#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty());
    for entry in record.context().entries() {
        if entry.origin == Origin::Output {
            assert_eq!(entry.text(), "outerfact");
        }
        if entry.text() == "innerfact" {
            assert_eq!(entry.origin, Origin::ImaginedOutput);
        }
    }
    assert_eq!(
        record.context().search("nothing", 8)[0].origin,
        Origin::Refusal
    );
}

struct ParallelOracle;
impl Oracle for ParallelOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        match prompt {
            "left" => Some("leftsecret".to_string()),
            "right" => Some("rightsecret".to_string()),
            _ => None,
        }
    }
}
struct NoModules;
impl ModuleResolver for NoModules {
    fn resolve(&self, _: &ModuleName) -> Result<Option<String>, String> {
        Ok(None)
    }
}

#[test]
fn parallel_branches_search_snapshots_and_merge_outputs_once() {
    let source = r#"([judge] ("left" (?~ "rightsecret")) ("right" (?~ "leftsecret")))"#;
    let mut record = empty_record();
    let result = orchestrate_parallel(
        &parse(source).unwrap(),
        &mut record,
        &ParallelOracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    for firing in &result.firings {
        if firing.agent.starts_with("?~") {
            assert!(!firing
                .answer
                .as_deref()
                .unwrap_or_default()
                .contains("[output"));
        }
    }
    let outputs: Vec<_> = record
        .context()
        .entries()
        .iter()
        .filter(|entry| entry.origin == Origin::Output)
        .map(|entry| entry.text())
        .collect();
    assert_eq!(outputs, ["leftsecret", "rightsecret"]);
    assert_eq!(record.len(), 2, "parallel search must not create evidence");
    assert_eq!(
        record.context().search("leftsecret", 8)[0].origin,
        Origin::Output
    );
}

#[test]
fn imported_source_is_searchable() {
    let modules = MemoryModules::default().with("fixture", "(~ named () 'hiddenamethyst)");
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse(r#"(# fixture) (?~ "hiddenamethyst")"#).unwrap(),
        &mut record,
        &ScriptedOracle::default(),
        &modules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty());
    assert!(record
        .context()
        .entries()
        .iter()
        .any(|entry| entry.text().contains("(~ named")));
}
