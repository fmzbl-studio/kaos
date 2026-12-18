//! Immutable evidence, version boundaries and lossless recovery.
use rebis_lang::memory::evidence::{deduplicate_lines, Evidence, EvidenceKind, EvidenceStore};

fn record(symbol: &str, text: &str) -> Evidence {
    Evidence {
        symbol: symbol.into(),
        subject: "src/parser.rs".into(),
        kind: EvidenceKind::Source,
        generation: 0,
        text: text.into(),
        dependencies: vec![],
    }
}

#[test]
fn collection_keeps_exact_originals_versions_and_dependencies() {
    let mut store = EvidenceStore::default();
    let source = record("E1", "let original = \"文🙂\";\n");
    store.retain(source.clone()).unwrap();
    let mut changed = record("E2", "edit refused: ambiguous anchor");
    changed.kind = EvidenceKind::Change;
    changed.generation = 1;
    changed.dependencies.push("E1".into());
    store.retain(changed.clone()).unwrap();
    assert_eq!(store.reachable(&["E2".into()]).unwrap().len(), 2);
    assert!(store.reachable(&["missing".into()]).is_err());
    let mut invalid = source.clone();
    invalid.text = "replacement".into();
    assert!(store.retain(invalid).is_err());
    for budget in [0, 50, 100, 512] {
        assert!(source.project(budget, "").len() <= budget);
    }
    assert_eq!(store.get("E1").unwrap().text, source.text);
    assert!(changed.header().contains("observed-generation=1"));
    assert!(store
        .recall("E1", 0, 8)
        .contains("next=recall query=evidence:E1:8"));
    for offset in 0..source.text.len() {
        let page = store.recall("E1", offset, 4);
        assert!(!page.contains('\u{fffd}'));
    }
}

#[test]
fn log_reduction_does_not_rewrite_source_or_hide_middle_failure() {
    let repeated = "    important_repeated_statement();\n".repeat(40);
    assert_eq!(
        record("E1", &repeated)
            .project(8192, "")
            .split_once('\n')
            .unwrap()
            .1,
        repeated
    );
    assert!(deduplicate_lines(&repeated).contains("39 more times"));
    let log = format!(
        "{}AssertionError: expected None, got 0\n{}exit=1\n",
        "log context\n".repeat(1000),
        "later output\n".repeat(1000)
    );
    let mut diagnostic = record("E2", &log);
    diagnostic.kind = EvidenceKind::Diagnostic;
    let projected = diagnostic.project(1024, "");
    assert!(projected.contains("AssertionError: expected None, got 0"));
    assert!(projected.contains("exit=1"));
    assert!(projected.len() <= 1024);
    assert_eq!(diagnostic.text, log);
}
