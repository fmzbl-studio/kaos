//! Public-API conformance and edge-case coverage for the Rebis language.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use rebis_lang::{
    content_tokens, format, invert_syntax, mandala, orchestrate, orchestrate_with_limits,
    orchestrate_with_observer, orchestrate_with_runtime, parse, pretty_format, run, tree,
    tree_scored, ExecutionEvent, Expr, ModuleName, ModuleResolver, Oracle, Record,
    RuntimeDiagnostic, RuntimeLimits, MAX_SOURCE_BYTES, MAX_SYNTAX_DEPTH,
};

#[derive(Default)]
struct ScriptedOracle {
    answers: RefCell<VecDeque<Option<String>>>,
    prompts: RefCell<Vec<String>>,
}

impl ScriptedOracle {
    fn new(answers: &[Option<&str>]) -> Self {
        Self {
            answers: RefCell::new(
                answers
                    .iter()
                    .map(|answer| answer.map(str::to_string))
                    .collect(),
            ),
            prompts: RefCell::new(Vec::new()),
        }
    }

    fn prompts(&self) -> Vec<String> {
        self.prompts.borrow().clone()
    }
}

impl Oracle for ScriptedOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.prompts.borrow_mut().push(prompt.to_string());
        self.answers.borrow_mut().pop_front().flatten()
    }
}

struct FailedOracle;

impl Oracle for FailedOracle {
    fn fire(&self, _prompt: &str) -> Option<String> {
        None
    }

    fn try_fire(&self, _prompt: &str) -> Result<Option<String>, String> {
        Err("provider timed out".to_string())
    }
}

#[derive(Default)]
struct MemoryModules {
    sources: BTreeMap<String, String>,
    requests: RefCell<Vec<String>>,
}

impl MemoryModules {
    fn with(mut self, name: &str, source: &str) -> Self {
        self.sources.insert(name.to_string(), source.to_string());
        self
    }
}

impl ModuleResolver for MemoryModules {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        self.requests.borrow_mut().push(module.to_string());
        Ok(self.sources.get(module.as_str()).cloned())
    }
}

fn empty_record() -> Record {
    Record::from_texts::<&str>(&[])
}

fn strings(values: &[&str]) -> BTreeSet<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn assert_score(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < f32::EPSILON,
        "{actual} != {expected}"
    );
}

// Syntax and formatting -------------------------------------------------------

#[test]
fn whitespace_is_semantically_irrelevant_outside_prompts() {
    let compact = parse("(-> \"inspect\" \"report\")").unwrap();
    let spacious = parse("\n (  ->\n\t\"inspect\"   \n \"report\"  ) \n").unwrap();
    assert_eq!(compact, spacious);
}

#[test]
fn whitespace_and_structural_characters_inside_prompts_are_raw_text() {
    let expr = parse(r#""  keep ( -> [ ] ~ ' , and  spaces  ""#).unwrap();
    assert_eq!(
        expr,
        Expr::Prompt("  keep ( -> [ ] ~ ' , and  spaces  ".into())
    );
}

#[test]
fn prompt_escapes_and_unicode_round_trip_through_both_formatters() {
    let expr = Expr::Prompt("línea one\n\t\"quoted\" \\ λ 🜍\r".into());
    for rendered in [format(&expr), pretty_format(&expr)] {
        assert_eq!(parse(&rendered).unwrap(), expr, "rendered as {rendered:?}");
    }
}

#[test]
fn arrow_chains_are_left_associative() {
    let parsed = parse("(-> a b c d)").unwrap();
    let expected = Expr::Forward(
        Box::new(Expr::Forward(
            Box::new(Expr::Forward(
                Box::new(Expr::Symbol("a".into())),
                Box::new(Expr::Symbol("b".into())),
            )),
            Box::new(Expr::Symbol("c".into())),
        )),
        Box::new(Expr::Symbol("d".into())),
    );
    assert_eq!(parsed, expected);
}

#[test]
fn backflow_is_forward_with_its_operands_swapped() {
    // `run_flow` calls itself with (producer, consumer) = (b, a) for
    // `Backflow` and (a, b) for `Forward`, and `direction` affects only the
    // emitted trace event — so `(<- a b)` and `(-> b a)` are not merely
    // similar, they are the identical computation under different argument
    // order. Same prompts, same routed input, same final answer.
    let oracle_backflow = ScriptedOracle::new(&[Some("A"), Some("B")]);
    let mut record_backflow = empty_record();
    let backflow = orchestrate(
        &parse(r#"(<- "a" "b")"#).unwrap(),
        &mut record_backflow,
        &oracle_backflow,
    );
    let oracle_forward = ScriptedOracle::new(&[Some("A"), Some("B")]);
    let mut record_forward = empty_record();
    let forward = orchestrate(
        &parse(r#"(-> "b" "a")"#).unwrap(),
        &mut record_forward,
        &oracle_forward,
    );
    assert_eq!(oracle_backflow.prompts(), oracle_forward.prompts());
    assert_eq!(backflow.output, forward.output);
}

#[test]
fn arrow_composition_is_associative() {
    // `(-> (-> a b) c)` and `(-> a (-> b c))` are the same program: `c`
    // receives exactly `b`'s answer either way, because `run_flow` routes
    // only the producer's own top-level answer — never everything fired
    // since some shared start — so neither grouping can see further back
    // than the stage immediately before it. See `docs/ALGEBRA.md`.
    let oracle_left = ScriptedOracle::new(&[Some("A"), Some("B"), Some("C")]);
    let mut record_left = empty_record();
    let _ = orchestrate(
        &parse(r#"(-> (-> "a" "b") "c")"#).unwrap(),
        &mut record_left,
        &oracle_left,
    );
    let oracle_right = ScriptedOracle::new(&[Some("A"), Some("B"), Some("C")]);
    let mut record_right = empty_record();
    let _ = orchestrate(
        &parse(r#"(-> "a" (-> "b" "c"))"#).unwrap(),
        &mut record_right,
        &oracle_right,
    );
    assert_eq!(oracle_left.prompts(), oracle_right.prompts());
    let c_sees = &oracle_left.prompts()[2];
    assert!(c_sees.ends_with('B'));
    assert!(!c_sees.contains('A'));
}

#[test]
fn arrow_has_a_real_identity() {
    // `(-> a (.))` and `(-> (.) a)` are both just `a`: `(.)` fires
    // nothing and answers with whatever it was handed, unchanged.
    let oracle_right = ScriptedOracle::new(&[Some("A")]);
    let mut record_right = empty_record();
    let right = orchestrate(
        &parse(r#"(-> "a" (.))"#).unwrap(),
        &mut record_right,
        &oracle_right,
    );
    assert_eq!(oracle_right.prompts(), ["a"]);
    assert_eq!(right.output.as_deref(), Some("A"));

    let oracle_left = ScriptedOracle::new(&[Some("A")]);
    let mut record_left = empty_record();
    let left = orchestrate(
        &parse(r#"(-> (.) "a")"#).unwrap(),
        &mut record_left,
        &oracle_left,
    );
    // `(.)` with no prior input fires nothing and answers with `None`, so
    // `a` receives no `INPUT:` section at all — an absent identity is still
    // an identity, just one with nothing yet to carry forward.
    assert_eq!(oracle_left.prompts(), ["a"]);
    assert_eq!(left.output.as_deref(), Some("A"));
}

#[test]
fn syntax_inversion_dualizes_every_structural_orientation() {
    let expression = parse("([judge] (-> a b) (<- c (-> d e)))").unwrap();
    let dual = invert_syntax(&expression);
    assert_eq!(format(&dual), "([judge] (<- a b) (-> c (<- d e)))");
    assert_eq!(invert_syntax(&dual), expression);
}

#[test]
fn orchestration_expands_a_macro_before_inverting_its_syntax() {
    let source = r#"
      (~ pipeline () '(-> "producer" "consumer"))
      (^ (pipeline))
    "#;
    let oracle = ScriptedOracle::new(&[Some("from consumer"), Some("done")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);

    let prompts = oracle.prompts();
    assert_eq!(prompts[0], "consumer");
    assert!(prompts[1].starts_with("producer\n\nINPUT:\nfrom consumer"));
    assert!(result.events.contains(&ExecutionEvent::SyntaxInverted));
    assert!(result.events.iter().any(|event| matches!(
        event,
        ExecutionEvent::MacroExpanded { name, .. } if name == "pipeline"
    )));
}

#[test]
fn inversion_of_a_scope_dualizes_local_macro_calls_exactly_once() {
    let source = r#"
      (^ (
        (~ pipeline () '(-> "producer" "consumer"))
        (pipeline)))
    "#;
    let oracle = ScriptedOracle::new(&[Some("from consumer"), Some("done")]);
    let mut record = empty_record();
    let _ = orchestrate(&parse(source).unwrap(), &mut record, &oracle);

    let prompts = oracle.prompts();
    assert_eq!(prompts[0], "consumer");
    assert!(prompts[1].starts_with("producer\n\nINPUT:\nfrom consumer"));
}

#[test]
fn inversion_preserves_percent_conditionals() {
    let source = r#"
      (~ choose () "1")
      (^ (% (choose) "selected" "must not run"))
    "#;
    let oracle = ScriptedOracle::new(&[Some("1"), Some("ok")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);

    assert_eq!(oracle.prompts(), ["1", "selected"]);
    assert_eq!(result.output.as_deref(), Some("ok"));
    assert!(result
        .events
        .contains(&ExecutionEvent::BranchSelected { decision: true }));
}

#[test]
fn singleton_group_is_preserved_as_an_abstraction_boundary() {
    assert_eq!(
        parse("((\"higher\"))").unwrap(),
        Expr::Compose(vec![Expr::Compose(vec![Expr::Prompt("higher".into())])])
    );
}

#[test]
fn complex_program_round_trips_through_compact_and_pretty_source() {
    let source = r#"
      (
        (~ apply (worker value) '(,worker ,value))
        (~ pipeline (value) '(-> ,value (["mediate"] ,value "review")))
        (apply pipeline "inspect"))
    "#;
    let expr = parse(source).unwrap();
    assert_eq!(parse(&format(&expr)).unwrap(), expr);
    let pretty = pretty_format(&expr);
    assert!(pretty.lines().count() >= 8);
    assert!(!pretty.lines().any(|line| line.trim() == ")"));
    assert_eq!(parse(&pretty).unwrap(), expr);
}

#[test]
fn deeply_nested_valid_program_round_trips_without_losing_depth() {
    let depth = 96;
    let source = format!("{}\"core\"{}", "(".repeat(depth), ")".repeat(depth));
    let expr = parse(&source).unwrap();
    assert_eq!(parse(&format(&expr)).unwrap(), expr);
    assert_eq!(parse(&pretty_format(&expr)).unwrap(), expr);
}

#[test]
fn parser_rejects_resource_exhaustion_before_recursive_descent() {
    let too_deep = format!(
        "{}\"core\"{}",
        "(".repeat(MAX_SYNTAX_DEPTH + 1),
        ")".repeat(MAX_SYNTAX_DEPTH + 1)
    );
    assert!(parse(&too_deep)
        .unwrap_err()
        .message
        .contains("maximum syntax depth"));

    let too_many_quotes = format!("{}\"core\"", "'".repeat(MAX_SYNTAX_DEPTH + 1));
    assert!(parse(&too_many_quotes)
        .unwrap_err()
        .message
        .contains("maximum syntax depth"));

    let too_large = "x".repeat(MAX_SOURCE_BYTES + 1);
    assert!(parse(&too_large)
        .unwrap_err()
        .message
        .contains("maximum source size"));
}

#[test]
fn malformed_programs_report_a_location_and_specific_diagnostic() {
    let cases = [
        ("", "empty expression"),
        ("()", "empty group"),
        ("(a", "unbalanced `(`"),
        ("([a]", "unbalanced `(`"),
        ("([] a)", "exactly one"),
        ("([a b] c)", "exactly one"),
        ("([a])", "at least one branch"),
        ("(->)", "at least two operands"),
        ("(-> a)", "at least two operands"),
        ("(~ f x x)", "parameters must be a list"),
        ("(~ f (\"x\") x)", "parameters must be symbols"),
        ("(~ f (x) x y)", "exactly one body"),
        ("(~ f (x x) x)", "duplicate function parameter"),
        ("(~ # (x) x)", "reserved for module imports"),
        ("\"unterminated", "unterminated quoted prompt"),
        ("'", "quote needs an expression"),
        (",", "unquote needs an expression"),
    ];
    for (source, expected) in cases {
        let error = parse(source).expect_err(source);
        assert!(
            error.message.contains(expected),
            "{source:?}: expected {expected:?}, got {error}"
        );
        assert!(error.offset.is_some(), "{source:?} has no error offset");
    }
}

#[test]
fn hash_import_is_structural_and_module_names_are_validated() {
    let imported = parse("(# std/loops)").unwrap();
    assert_eq!(format(&imported), "(# std/loops)");
    assert_eq!(pretty_format(&imported), "(# std/loops)");
    for invalid in ["(#)", "(# one two)", "(# ../escape)", "(# /root)"] {
        assert!(parse(invalid).is_err(), "accepted invalid import {invalid}");
    }
}

#[test]
fn imported_hypersigil_definitions_are_available_lexically() {
    let modules =
        MemoryModules::default().with("tools", "((~ inspect (target) '(-> ,target \"verify\")))");
    let oracle = ScriptedOracle::new(&[Some("analysis"), Some("verified")]);
    let mut record = empty_record();
    let mut events = Vec::new();
    let result = orchestrate_with_runtime(
        &parse("((# tools) (inspect \"parser\"))").unwrap(),
        &mut record,
        &oracle,
        &modules,
        &mut |event| events.push(event.clone()),
    );

    assert_eq!(oracle.prompts()[0], "parser");
    assert!(oracle.prompts()[1].starts_with("verify\n\nINPUT:"));
    assert_eq!(result.output.as_deref(), Some("verified"));
    assert!(result.diagnostics.is_empty());
    assert!(events.iter().any(|event| matches!(
        event,
        ExecutionEvent::ModuleLoaded { module, definitions: 1 }
            if module.as_str() == "tools"
    )));
}

#[test]
fn modules_can_reexport_nested_imports_and_are_cached_per_run() {
    let modules = MemoryModules::default()
        .with("lib/base", "(~ identity (value) ',value)")
        .with("lib/prelude", "((# lib/base) (~ twice (x) '(-> ,x ,x)))");
    let oracle = ScriptedOracle::new(&[Some("first"), Some("second")]);
    let mut record = empty_record();
    let result = orchestrate_with_runtime(
        &parse("((# lib/prelude) (# lib/prelude) (identity \"ready\"))").unwrap(),
        &mut record,
        &oracle,
        &modules,
        &mut |_| {},
    );

    assert_eq!(result.output.as_deref(), Some("first"));
    assert!(result.diagnostics.is_empty());
    let requests = modules.requests.borrow();
    assert_eq!(
        requests
            .iter()
            .filter(|name| *name == "lib/prelude")
            .count(),
        1
    );
    assert_eq!(
        requests.iter().filter(|name| *name == "lib/base").count(),
        1
    );
}

#[test]
fn a_type_declaration_living_in_an_imported_module_is_still_enforced() {
    // Three compounding gaps used to make this silently do nothing: a
    // module whose top level held a bare `(_ f A B)` alongside its `~`
    // definitions was refused as "not shaped like a module" before this was
    // fixed (nothing in it — no signature, no definition — ever resolved at
    // all); `run_orchestration` typechecked only the raw entry file, never
    // resolving `(# ...)` first, so a declaration surviving import would
    // still never be seen; and even fully resolved, `f`'s own quoted body
    // stored a nested call as a bare structural group rather than
    // `Expr::Call`, invisible to the checker regardless. This is the
    // ordinary shape a real program is actually written in — an entry file
    // that imports the module holding the real logic — not a synthetic
    // single-file repro.
    let modules = MemoryModules::default().with(
        "lib",
        r#"(
             (_ f Number Verdict)
             (_ g Verdict Report)
             (~ f (x) '"f")
             (~ g (x) '"g")
             (~ pipeline (x) '(-> (f ,x) (g ,x)))
           )"#,
    );
    let oracle = ScriptedOracle::default();
    let mut record = empty_record();
    let result = orchestrate_with_runtime(
        &parse("((# lib) (pipeline 1))").unwrap(),
        &mut record,
        &oracle,
        &modules,
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert!(!oracle.prompts().is_empty());

    let broken_modules = MemoryModules::default().with(
        "lib",
        r#"(
             (_ f Number Verdict)
             (_ g Report Summary)
             (~ f (x) '"f")
             (~ g (x) '"g")
             (~ pipeline (x) '(-> (f ,x) (g ,x)))
           )"#,
    );
    let oracle = ScriptedOracle::default();
    let mut record = empty_record();
    let result = orchestrate_with_runtime(
        &parse("((# lib) (pipeline 1))").unwrap(),
        &mut record,
        &oracle,
        &broken_modules,
        &mut |_| {},
    );
    assert!(
        oracle.prompts().is_empty(),
        "a refused run must fire nothing"
    );
    assert_eq!(result.diagnostics.len(), 1);
    assert!(
        matches!(
            &result.diagnostics[0],
            RuntimeDiagnostic::TypeMismatch { message }
                if message.contains("Verdict") && message.contains("Report")
        ),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn module_graph_failures_are_typed_and_side_effect_free() {
    let cases = [
        (
            MemoryModules::default(),
            "((# missing) \"must still be explicit\")",
            "module `missing` was not found",
        ),
        (
            MemoryModules::default().with("bad", "(\"executable\")"),
            "(# bad)",
            "modules contain only",
        ),
        (
            MemoryModules::default()
                .with("a", "(# b)")
                .with("b", "(# a)"),
            "(# a)",
            "module import cycle: a -> b -> a",
        ),
    ];
    for (modules, source, expected) in cases {
        let oracle = ScriptedOracle::default();
        let mut record = empty_record();
        let result = orchestrate_with_runtime(
            &parse(source).unwrap(),
            &mut record,
            &oracle,
            &modules,
            &mut |_| {},
        );
        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.to_string().contains(expected)));
        if !source.contains("must still") {
            assert!(oracle.prompts().is_empty());
        }
    }
}

#[test]
fn utf8_error_offsets_are_byte_offsets() {
    let error = parse("λ )").unwrap_err();
    assert_eq!(error.offset, Some("λ ".len()));
}

// Record and deterministic calculus -----------------------------------------

#[test]
fn tokenization_lowercases_deduplicates_and_drops_noise() {
    assert_eq!(
        content_tokens("THE Parser, parser! Δelta x 42 and café."),
        strings(&["42", "café", "parser", "x", "δelta"])
    );
}

#[test]
fn one_character_content_survives_but_contraction_tails_do_not() {
    // A two-character floor could not tell `C` from the `t` of `can't`, so it
    // deleted both — and a chemistry run could not recall on its own elements.
    // The tails are stopwords now; the content is kept.
    assert_eq!(
        content_tokens("Add C to the ketone; it can't reach N or O."),
        strings(&["add", "c", "ketone", "n", "o", "reach"])
    );
}

#[test]
fn a_record_tokenizes_its_topic_exactly_as_its_evidence() {
    // Filter one and not the other and a recall searches under terms the
    // record's own lines could never carry.
    let record = Record::with_stopwords(&["the parser failed"], ["parser".to_string()]);
    assert!(
        record.tokens("parser").is_empty(),
        "the topic obeys the record's list, not the default one"
    );
    assert!(
        record.recall("parser", 8, 512).is_empty(),
        "a stopword reaches no evidence, however often the raw text says it"
    );
}

#[test]
fn recall_is_bounded_by_characters_not_only_by_lines() {
    // Four lines of equal weight: the three short ones are newer, so they rank
    // first, and the long one is what the budget has to refuse.
    let long = "parser ".repeat(60); // ~420 characters, all on one line
    let record = Record::from_texts(&[long.as_str(), "parser", "parser", "parser"]);
    let within = record.recall("parser", 8, 100);
    assert_eq!(
        within.lines.len(),
        3,
        "the line the budget cannot afford is left behind, under a line cap that would have taken it"
    );
    let roomy = record.recall("parser", 8, 5000);
    assert_eq!(
        roomy.lines.len(),
        4,
        "the same four lines all fit under a budget that affords them"
    );
}

#[test]
fn the_strongest_line_comes_back_however_long_it_is() {
    // Returning nothing would read as "the record knows nothing about this",
    // which is a different claim from "its evidence was long".
    let record = Record::from_texts(&["parser ".repeat(200).as_str()]);
    let found = record.recall("parser", 8, 10);
    assert_eq!(found.lines.len(), 1, "never empty for want of budget");
    assert_eq!(
        found.text_within(&record, 10).chars().count(),
        11,
        "ten characters and the mark that says it was cut"
    );
    assert!(found.text_within(&record, 10).ends_with('…'));
}

#[test]
fn record_ignores_empty_lines_and_preserves_trimmed_raw_evidence() {
    let mut record = Record::from_texts(&[" \n the and or \n  Parser failed here  \n"]);
    assert_eq!(record.len(), 1);
    assert_eq!(record.raw(0), Some("Parser failed here"));
    assert!(record.line(0).unwrap().contains("parser"));
    assert_eq!(record.raw(1), None);
    assert_eq!(record.line(1), None);

    record.append_text("\nPatch fixed parser\n");
    assert_eq!(record.len(), 2);
    assert_eq!(record.raw(1), Some("Patch fixed parser"));
}

#[test]
fn composition_unions_terms_and_evidence() {
    let record = Record::from_texts(&["parser regression", "viewer regression", "unrelated note"]);
    let concept = run("(\"parser\" \"viewer\")", &record).unwrap();
    assert_eq!(concept.terms, strings(&["parser", "viewer"]));
    assert_eq!(concept.evidence, [0, 1].into_iter().collect());
    assert_score(concept.score, 1.0);
}

#[test]
fn forward_and_reversed_backflow_obey_the_same_law() {
    let record = Record::from_texts(&[
        "parser compiler shared",
        "compiler backend",
        "viewer frontend",
    ]);
    let forward = run("(-> \"parser\" \"compiler\")", &record).unwrap();
    let backflow = run("(<- \"compiler\" \"parser\")", &record).unwrap();
    assert_eq!(forward, backflow);
}

#[test]
fn arrows_fail_soft_with_an_empty_record() {
    let record = empty_record();
    let related = run("(-> \"parser\" \"parser\")", &record).unwrap();
    let unrelated = run("(-> \"parser\" \"viewer\")", &record).unwrap();
    assert_score(related.score, 1.0);
    assert_score(unrelated.score, 0.0);
    assert!(related.evidence.is_empty());
}

#[test]
fn square_finds_shared_record_ground_and_scores_the_overlap() {
    let record = Record::from_texts(&[
        "parser benchmark shared",
        "parser isolated",
        "benchmark isolated",
    ]);
    let concept = run("([\"parser\"] \"benchmark\")", &record).unwrap();
    assert!(concept.evidence.contains(&0));
    assert!(concept.score > 0.0 && concept.score <= 1.0);
    assert!(concept.terms.contains("parser") || concept.terms.contains("benchmark"));
}

#[test]
fn unresolved_square_preserves_both_sides_with_zero_score() {
    let concept = run("([\"alpha\"] \"omega\")", &empty_record()).unwrap();
    assert_eq!(concept.terms, strings(&["alpha", "omega"]));
    assert!(concept.evidence.is_empty());
    assert_score(concept.score, 0.0);
}

// Deterministic mediation ----------------------------------------------------

#[test]
fn pure_symbol_mediator_judges_without_firing_a_model_for_mediation() {
    // Two prompts answer; the symbol mediator judges deterministically.
    // Exactly two model calls happen — none for the mediator.
    let oracle = ScriptedOracle::new(&[
        Some("the parser benchmark improved"),
        Some("bananas are yellow"),
    ]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"([parser-benchmark] "measure the parser" "off topic")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(oracle.prompts().len(), 2);
    assert_eq!(
        result.output.as_deref(),
        Some("the parser benchmark improved")
    );
    assert!(result
        .events
        .iter()
        .any(|event| matches!(event, ExecutionEvent::MediatorResolved { result: 1, .. })));
}

#[test]
fn an_inverted_symbol_stays_a_deterministic_mediator() {
    let oracle = ScriptedOracle::new(&[
        Some("the parser benchmark improved"),
        Some("bananas are yellow"),
    ]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"([(^ parser-benchmark)] "measure the parser" "off topic")"#).unwrap(),
        &mut record,
        &oracle,
    );

    assert_eq!(oracle.prompts().len(), 2);
    assert_eq!(
        result.output.as_deref(),
        Some("the parser benchmark improved")
    );
}

#[test]
fn pure_symbol_mediator_yields_nothing_when_no_answer_round_trips() {
    let oracle = ScriptedOracle::new(&[Some("bananas are yellow"), Some("the sky is blue")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"([parser-benchmark] "one" "two")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(result.output, None);
    assert!(!result
        .events
        .iter()
        .any(|event| matches!(event, ExecutionEvent::MediatorResolved { .. })));
}

#[test]
fn prompt_mediators_still_mediate_and_conditionals_stay_lazy() {
    // A prompted mediator is unaffected by deterministic mediation.
    let oracle = ScriptedOracle::new(&[Some("branch answer"), Some("mediated verdict")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse(r#"(["combine"] "branch")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(result.output.as_deref(), Some("mediated verdict"));
}

// Full orchestration ---------------------------------------------------------

#[test]
fn prompt_is_fired_verbatim_and_answer_becomes_output_and_evidence() {
    let prompt = "Fix (parser) -> safely [today]";
    let oracle = ScriptedOracle::new(&[Some("parser fix evidence")]);
    let mut record = empty_record();
    let result = orchestrate(&Expr::Prompt(prompt.into()), &mut record, &oracle);
    assert_eq!(oracle.prompts(), [prompt]);
    assert_eq!(result.output.as_deref(), Some("parser fix evidence"));
    assert_eq!(result.firings[0].prompt, prompt);
    assert_eq!(record.len(), 1);
}

#[test]
fn nothing_is_traced_but_not_returned_or_recorded() {
    let oracle = ScriptedOracle::new(&[Some(" NOTHING\n")]);
    let mut record = empty_record();
    let result = orchestrate(&parse("\"question\"").unwrap(), &mut record, &oracle);
    assert_eq!(result.output, None);
    assert_eq!(result.firings[0].answer.as_deref(), Some(" NOTHING\n"));
    assert!(record.is_empty());
}

#[test]
fn provider_failure_is_not_misreported_as_a_model_decline() {
    let mut record = empty_record();
    let result = orchestrate(&parse("\"question\"").unwrap(), &mut record, &FailedOracle);
    assert_eq!(result.output, None);
    assert_eq!(result.firings.len(), 1);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::OracleFailure {
            message: "provider timed out".into(),
        }]
    );
}

#[test]
fn host_model_call_budget_is_enforced_before_the_provider_boundary() {
    let oracle = ScriptedOracle::new(&[Some("first"), Some("must not be used")]);
    let modules = MemoryModules::default();
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse("(\"one\" \"two\")").unwrap(),
        &mut record,
        &oracle,
        &modules,
        RuntimeLimits::standard().with_model_calls(1),
        &mut |_| {},
    );

    assert_eq!(oracle.prompts(), ["one"]);
    assert_eq!(result.firings.len(), 1);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ModelCallLimit { limit: 1 }]
    );
}

#[test]
fn host_can_disable_module_loading_with_a_zero_budget() {
    let oracle = ScriptedOracle::default();
    let modules = MemoryModules::default().with("tools", "(~ tool (x) ',x)");
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse("(# tools)").unwrap(),
        &mut record,
        &oracle,
        &modules,
        RuntimeLimits::standard().with_module_imports(0),
        &mut |_| {},
    );

    assert!(modules.requests.borrow().is_empty());
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ModuleLimit { limit: 0 }]
    );
}

#[test]
fn forward_arrow_routes_only_the_producers_final_answer() {
    // Only the producer's OWN top-level answer routes — not everything it
    // fired along the way. `("first" "second")` answers with its last item,
    // and "second" answers "nothing" (filtered to no value), so the
    // consumer receives nothing, even though "first" did produce a real
    // answer earlier in the same subgraph.
    let oracle = ScriptedOracle::new(&[
        Some("first answer"),
        Some("nothing"),
        Some("consumer answer"),
    ]);
    let mut record = empty_record();
    let expr = parse("(-> (\"first\" \"second\") \"consumer\")").unwrap();
    let result = orchestrate(&expr, &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["first", "second", "consumer"]);
    assert_eq!(result.output.as_deref(), Some("consumer answer"));
}

#[test]
fn backflow_executes_right_first_and_routes_into_left() {
    let oracle = ScriptedOracle::new(&[Some("right value"), Some("left result")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse("(<- \"left consumer\" \"right producer\")").unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(
        oracle.prompts(),
        ["right producer", "left consumer\n\nINPUT:\nright value"]
    );
    assert_eq!(result.output.as_deref(), Some("left result"));
}

#[test]
fn square_runs_all_branches_in_order_then_mediator() {
    let oracle = ScriptedOracle::new(&[Some("A"), None, Some("C"), Some("synthesis")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse("([\"merge\"] \"one\" \"two\" \"three\")").unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(
        oracle.prompts(),
        [
            "one",
            "two",
            "three",
            "merge\n\nINPUT:\nRESULT 1:\nA\n\nRESULT 2:\nC"
        ]
    );
    assert_eq!(result.output.as_deref(), Some("synthesis"));
}

#[test]
fn nested_groups_raise_abstraction_without_changing_raw_prompt() {
    let oracle = ScriptedOracle::new(&[Some("a"), Some("b"), Some("c")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse("(\"level one\" (\"level two\" (\"level three\")))").unwrap(),
        &mut record,
        &oracle,
    );
    let levels: Vec<_> = result
        .firings
        .iter()
        .map(|firing| (firing.prompt.as_str(), firing.abstraction))
        .collect();
    assert_eq!(
        levels,
        [("level one", 1), ("level two", 2), ("level three", 3)]
    );
}

#[test]
fn final_executable_item_is_the_value_of_a_group() {
    let oracle = ScriptedOracle::new(&[Some("first"), Some("last")]);
    let mut record = empty_record();
    let result = orchestrate(
        &parse("(\"discarded structural value\" \"returned value\")").unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(result.output.as_deref(), Some("last"));
}

#[test]
fn macro_arguments_are_structural_and_prompts_are_not_textually_interpolated() {
    let source = r#"
      ((~ wrap (value) '(-> ,value "literal value stays literal"))
       (wrap "argument prompt"))
    "#;
    let oracle = ScriptedOracle::new(&[Some("argument answer"), Some("done")]);
    let mut record = empty_record();
    let _ = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(
        oracle.prompts(),
        [
            "argument prompt",
            "literal value stays literal\n\nINPUT:\nargument answer"
        ]
    );
}

#[test]
fn top_level_definitions_scope_over_later_forms_without_an_outer_group() {
    let source = r#"
      (~ investigate (topic)
        (-> topic "Investigate this topic in depth"))

      (investigate "fibonacci")
    "#;
    let oracle = ScriptedOracle::new(&[Some("seed"), Some("detailed report")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.output.as_deref(), Some("detailed report"));
    assert_eq!(
        oracle.prompts(),
        [
            "fibonacci",
            "Investigate this topic in depth\n\nINPUT:\nseed"
        ]
    );
}

#[test]
fn inner_macro_parameter_shadows_outer_binding() {
    let source = r#"
      ((~ outer (x)
          '((~ inner (x) ',x)
            (inner "inner value")))
       (outer "outer value"))
    "#;
    let oracle = ScriptedOracle::new(&[Some("ok")]);
    let mut record = empty_record();
    let _ = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["inner value"]);
}

#[test]
fn higher_order_macro_can_receive_a_macro_as_an_argument() {
    let source = r#"
      ((~ apply (worker value) '(,worker ,value))
       (~ worker (value) '(-> ,value "verify"))
       (apply worker "implement"))
    "#;
    let oracle = ScriptedOracle::new(&[Some("patch"), Some("verified")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts()[0], "implement");
    assert!(oracle.prompts()[1].starts_with("verify\n\nINPUT:"));
    assert_eq!(result.output.as_deref(), Some("verified"));
}

#[test]
fn a_bare_call_applies_a_lambda_value_passed_as_the_argument_directly() {
    // No `'(,worker ,value)` idiom here — `invoke`'s own body is an ordinary
    // unquoted call, `(worker value)`, and `worker` is bound not to a name but
    // to an actual anonymous-macro VALUE. Before the substitute fix this left
    // `worker` as an unresolved callee and failed as `UndefinedMacro`.
    let source = r#"
      ((~ invoke (worker value) (worker value))
       (invoke (~ (v) '(-> ,v "verify")) "implement"))
    "#;
    let oracle = ScriptedOracle::new(&[Some("patch"), Some("verified")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts()[0], "implement");
    assert!(oracle.prompts()[1].starts_with("verify\n\nINPUT:"));
    assert_eq!(result.output.as_deref(), Some("verified"));
    assert!(result.diagnostics.is_empty());
}

#[test]
fn operate_dispatches_each_supported_glyph_identically_to_the_literal_form() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            r#"(operate "->" "a" "b")"#,
            r#"(-> "a" "b")"#,
            &["first", "second"],
        ),
        (
            r#"(operate "<-" "a" "b")"#,
            r#"(<- "a" "b")"#,
            &["first", "second"],
        ),
        (
            r#"(operate "%" "c" "yes" "no")"#,
            r#"(% "c" "yes" "no")"#,
            &["1", "picked yes"],
        ),
        (r#"(operate "$" "a" "b")"#, r#"($ "a" "b")"#, &["joined"]),
        (
            r#"(operate "><" "write a plan")"#,
            r#"(>< "write a plan")"#,
            &["\"finish\"", "done"],
        ),
        (r#"(operate "!" "keep me")"#, r#"(! "keep me")"#, &["kept"]),
        (r#"(operate "^" ($ "a"))"#, r#"(^ ($ "a"))"#, &["inverted"]),
    ];
    for (operated, literal, answers) in cases {
        let scripted: Vec<Option<&str>> = answers.iter().map(|a| Some(*a)).collect();
        let oracle_a = ScriptedOracle::new(&scripted);
        let mut record_a = empty_record();
        let result_a = orchestrate(&parse(operated).unwrap(), &mut record_a, &oracle_a);

        let oracle_b = ScriptedOracle::new(&scripted);
        let mut record_b = empty_record();
        let result_b = orchestrate(&parse(literal).unwrap(), &mut record_b, &oracle_b);

        assert_eq!(
            oracle_a.prompts(),
            oracle_b.prompts(),
            "operated: {operated}"
        );
        assert_eq!(result_a.output, result_b.output, "operated: {operated}");
        assert_eq!(
            result_a.diagnostics, result_b.diagnostics,
            "operated: {operated}"
        );
    }
}

#[test]
fn operate_folds_three_or_more_operands_the_same_way_a_written_arrow_does() {
    let oracle_a = ScriptedOracle::new(&[Some("first"), Some("second"), Some("third")]);
    let mut record_a = empty_record();
    let result_a = orchestrate(
        &parse(r#"(operate "->" "a" "b" "c")"#).unwrap(),
        &mut record_a,
        &oracle_a,
    );
    let oracle_b = ScriptedOracle::new(&[Some("first"), Some("second"), Some("third")]);
    let mut record_b = empty_record();
    let result_b = orchestrate(
        &parse(r#"(-> "a" "b" "c")"#).unwrap(),
        &mut record_b,
        &oracle_b,
    );
    assert_eq!(oracle_a.prompts(), oracle_b.prompts());
    assert_eq!(result_a.output, result_b.output);
}

#[test]
fn a_macro_parameter_threaded_into_operate_selects_the_operator_at_the_call_site() {
    let source = r#"
      ((~ combine (op a b) (operate op a b))
       (combine "->" "x" "y"))
    "#;
    let oracle = ScriptedOracle::new(&[Some("first"), Some("second")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["x", "y\n\nINPUT:\nfirst"]);
    assert_eq!(result.output.as_deref(), Some("second"));
    assert!(result.diagnostics.is_empty());
}

#[test]
fn operate_reports_typed_diagnostics_for_a_bad_name_or_arity_rather_than_panicking() {
    let cases = [
        (
            r#"(operate "nonsense" "a")"#,
            RuntimeDiagnostic::InvalidOperate {
                message: "`nonsense` is not an operator `operate` knows".into(),
            },
        ),
        (
            r#"(operate "%" "a" "b")"#,
            RuntimeDiagnostic::InvalidOperate {
                message: "`%` needs exactly three operands, received 2".into(),
            },
        ),
        (
            r#"(operate "->" "a")"#,
            RuntimeDiagnostic::InvalidOperate {
                message: "`->` needs at least two operands, received 1".into(),
            },
        ),
        (
            r#"(operate ("$" "not a name") "a" "b")"#,
            RuntimeDiagnostic::InvalidOperate {
                message: "the first operand must be a quoted operator name".into(),
            },
        ),
    ];
    for (source, expected) in cases {
        let oracle = ScriptedOracle::new(&[Some("unexpected"), Some("unexpected")]);
        let mut record = empty_record();
        let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
        assert_eq!(result.output, None, "source: {source}");
        assert_eq!(result.diagnostics, [expected], "source: {source}");
    }
}

#[test]
fn operate_is_reserved_and_cannot_be_redefined_or_rebound() {
    let cases = ["(~ operate (x) x)", "(= operate \"x\" \"x\")"];
    for source in cases {
        assert!(
            parse(source).is_err(),
            "expected a parse error reserving `operate`, source: {source}"
        );
    }
}

#[test]
fn a_bare_operator_glyph_is_a_value_a_macro_parameter_can_hold() {
    // No quotes, no `operate` — `op` is bound directly to the arrow, exactly
    // the way a bare macro name already could be.
    let source = r#"
      ((~ combine (op a b) (op a b))
       (combine -> "x" "y"))
    "#;
    let oracle = ScriptedOracle::new(&[Some("first"), Some("second")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["x", "y\n\nINPUT:\nfirst"]);
    assert_eq!(result.output.as_deref(), Some("second"));
    assert!(result.diagnostics.is_empty());
}

#[test]
fn a_bare_operator_glyph_at_call_head_behaves_identically_to_the_literal_form() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            r#"((~ c (op) (op "a" "b")) (c ->))"#,
            r#"(-> "a" "b")"#,
            &["first", "second"],
        ),
        (
            r#"((~ c (op) (op "a" "b")) (c <-))"#,
            r#"(<- "a" "b")"#,
            &["first", "second"],
        ),
        (
            r#"((~ c (op) (op "c" "yes" "no")) (c %))"#,
            r#"(% "c" "yes" "no")"#,
            &["1", "picked yes"],
        ),
        (
            r#"((~ c (op) (op "a" "b")) (c $))"#,
            r#"($ "a" "b")"#,
            &["joined"],
        ),
        (
            r#"((~ c (op) (op "a" "b")) (c ><))"#,
            r#"(>< "a" "b")"#,
            &["\"finish\"", "done"],
        ),
        (r#"((~ c (op) (op "a")) (c !))"#, r#"(! "a")"#, &["kept"]),
    ];
    for (with_symbol, literal, answers) in cases {
        let scripted: Vec<Option<&str>> = answers.iter().map(|a| Some(*a)).collect();
        let oracle_a = ScriptedOracle::new(&scripted);
        let mut record_a = empty_record();
        let result_a = orchestrate(&parse(with_symbol).unwrap(), &mut record_a, &oracle_a);

        let oracle_b = ScriptedOracle::new(&scripted);
        let mut record_b = empty_record();
        let result_b = orchestrate(&parse(literal).unwrap(), &mut record_b, &oracle_b);

        assert_eq!(
            oracle_a.prompts(),
            oracle_b.prompts(),
            "case: {with_symbol}"
        );
        assert_eq!(result_a.output, result_b.output, "case: {with_symbol}");
    }
}

#[test]
fn a_bare_glyph_still_heads_its_own_form_exactly_as_before() {
    // `parse_group` claims the token immediately after `(` before
    // `items_until` ever runs — a written `(-> a b)` is completely
    // unaffected by bare glyphs now being legal as plain operands.
    let oracle = ScriptedOracle::new(&[Some("first"), Some("second")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(r#"(-> "a" "b")"#).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["a", "b\n\nINPUT:\nfirst"]);
    assert_eq!(result.output.as_deref(), Some("second"));
}

#[test]
fn a_bare_glyph_the_grammar_does_not_accept_as_a_value_still_refuses() {
    // `=` and `+` remain excluded — binding/definitional forms `operate`
    // does not dispatch and a bare token would only invite confusion with
    // no corresponding runtime behaviour. `[` alone (without an immediate
    // `]`) is still refused too — only the empty pair names the mediator
    // form; `~` is legal now (see `a_bare_tilde_is_a_value_but_not_a_
    // dispatchable_operator`, just below) and `#` was never a distinct
    // token to begin with — it lexes as an ordinary word, distinguished
    // only by its string value later (module-import shape, the
    // `#`-reservation checks) — so neither is part of this refusal set.
    for source in ["(c [)", "(c =)", "(c +)"] {
        assert!(
            parse(source).is_err(),
            "expected a parse error, source: {source}"
        );
    }
}

#[test]
fn a_bare_tilde_is_a_value_but_not_a_dispatchable_operator() {
    // `~` parses as a bare value now — `(~ (params) body)` already has its
    // own complete first-class-value story as an anonymous macro, so a
    // caller can hold ITS name too, e.g. to recognise it inside a list of
    // names. But `expand_call`'s `OPERATOR_NAMES` deliberately excludes it:
    // defining a macro dynamically from a flat operand list is not a shape
    // `dispatch_operator` builds, so actually CALLING through a
    // tilde-bound parameter still fails, cleanly, as an undefined macro.
    assert!(parse("(c ~)").is_ok());
    let source = r#"
      ((~ combine (op) (op "x" "y"))
       (combine ~))
    "#;
    let oracle = ScriptedOracle::new(&[]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(result.output, None);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::UndefinedMacro { name: "~".into() }]
    );
}

/// A wrong argument count no longer reaches the evaluator at all: the type
/// checker proves it first and refuses the program, so the diagnostic is a
/// static one and the runtime `ArityMismatch` below it is unreachable from
/// source. What the case actually promised — nothing fires, no output, the
/// problem is named — is asserted here, one phase earlier.
#[test]
fn a_wrong_argument_count_is_refused_before_the_run() {
    let source = "((~ one (x) ,x) (one \"a\" \"must not fire\"))";
    let oracle = ScriptedOracle::new(&[Some("unexpected")]);
    let mut record = empty_record();
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert!(
        oracle.prompts().is_empty(),
        "a refused program fires nothing"
    );
    assert!(result.firings.is_empty());
    assert_eq!(result.output, None);
    let reported = format!("{:?}", result.diagnostics);
    assert!(
        reported.contains("arity mismatch") && reported.contains("one"),
        "{reported}"
    );
}

#[test]
fn unknown_and_wrong_arity_calls_are_typed_diagnostics() {
    let cases = [(
        "(missing \"must not fire\")",
        RuntimeDiagnostic::UndefinedMacro {
            name: "missing".into(),
        },
    )];
    for (source, expected) in cases {
        let oracle = ScriptedOracle::new(&[Some("unexpected")]);
        let mut record = empty_record();
        let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
        assert!(oracle.prompts().is_empty(), "source: {source}");
        assert!(result.firings.is_empty());
        assert_eq!(result.output, None);
        assert_eq!(result.diagnostics, [expected]);
    }
}

#[test]
fn runaway_self_recursive_macro_stops_at_the_expansion_budget() {
    let oracle = ScriptedOracle::default();
    let mut record = empty_record();
    let result = orchestrate(
        &parse("((~ forever () '(forever)) (forever))").unwrap(),
        &mut record,
        &oracle,
    );
    assert!(result.firings.is_empty());
    assert!(oracle.prompts().is_empty());
    assert_eq!(result.output, None);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ExpansionLimit {
            name: "forever".into(),
            limit: 256,
        }]
    );
}

#[test]
fn percent_binary_gate_is_lazy_and_accepts_surrounding_whitespace() {
    for (decision, selected, rejected) in [
        (" 1 ", "one branch", "zero branch"),
        ("0", "zero branch", "one branch"),
    ] {
        let oracle = ScriptedOracle::new(&[Some(decision), Some("selected output")]);
        let mut record = empty_record();
        let source = r#"
          ((~ decide () "choose")
           (% (decide) "one branch" "zero branch"))
        "#;
        let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
        assert_eq!(oracle.prompts(), ["choose", selected]);
        assert!(!oracle.prompts().iter().any(|prompt| prompt == rejected));
        assert_eq!(result.output.as_deref(), Some("selected output"));
    }
}

#[test]
fn invalid_percent_decision_runs_neither_branch() {
    let oracle = ScriptedOracle::new(&[Some("yes"), Some("must not be used")]);
    let mut record = empty_record();
    let source = r#"
      ((~ decide () "choose")
       (% (decide) "one branch" "zero branch"))
    "#;
    let result = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
    assert_eq!(oracle.prompts(), ["choose"]);
    assert_eq!(result.output, None);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::InvalidCondition {
            value: Some("yes".into()),
        }]
    );
}

#[test]
fn observer_receives_live_events_before_the_final_result_exists() {
    let oracle = ScriptedOracle::new(&[Some("source"), Some("result")]);
    let mut record = empty_record();
    let mut observed = Vec::new();
    let result = orchestrate_with_observer(
        &parse("(-> \"produce\" \"consume\")").unwrap(),
        &mut record,
        &oracle,
        &mut |event| observed.push(event.clone()),
    );

    assert!(matches!(observed[0], ExecutionEvent::PromptStarted { .. }));
    assert!(observed
        .iter()
        .any(|event| matches!(event, ExecutionEvent::FlowRouted { .. })));
    assert_eq!(observed, result.events);
    assert!(result.diagnostics.is_empty());
}

// Visualization contracts ---------------------------------------------------

#[test]
fn every_renderer_handles_all_structural_forms() {
    let expr = parse(
        r#"((# tools) (~ route (x) '(-> ,x "done")) (["merge"] (route "left") (^ (<- "a" "b"))))"#,
    )
    .unwrap();
    let record = Record::from_texts(&["left merge", "done merge", "a b"]);
    let syntax_tree = tree(&expr);
    let scored = tree_scored(&expr, &record);
    let circuit = mandala(&expr);

    assert!(syntax_tree.contains("λ macro route"));
    assert!(syntax_tree.contains("⇲ import tools"));
    assert!(syntax_tree.contains("□ mediator square"));
    assert!(syntax_tree.contains("^ syntax inverter"));
    assert!(syntax_tree.contains("→ forward"));
    assert!(syntax_tree.contains("← backflow"));
    assert!(scored.lines().all(|line| line.contains("line(s)")));
    assert!(circuit.starts_with("Rebis\n"));
    assert!(circuit.contains("~[route(x)]"));
    assert!(circuit.contains("⇲[tools]"));
    assert!(circuit.contains("[M:"));
}

#[test]
fn every_renderer_handles_identity() {
    // `(.)` only becomes `Expr::Identity` when `expand_call` resolves the
    // reserved name at expansion time (the same way `(operate ...)` only
    // becomes its built Expr there) — the raw parse of `(.)` is an
    // ordinary `Expr::Call`, so the renderers, which walk the parsed tree
    // directly, are exercised here by constructing `Expr::Identity` in
    // Rust rather than by parsing the source spelling.
    let expr = Expr::Forward(Box::new(Expr::Identity), Box::new(Expr::Prompt("a".into())));
    let syntax_tree = tree(&expr);
    let circuit = mandala(&expr);

    assert!(syntax_tree.contains("· identity"));
    assert!(circuit.contains("· id"));
}

// ── routing a run decides ─────────────────────────────────────────────────

/// `(/ ,name …)` — the model is whatever the name stands for.
///
/// Before this a selector was fixed where it was typed, so a macro could not
/// take one and a run could not choose one. An agent could write work for
/// another agent (that is `><`) but could not say which agent.
///
/// The two readings layer rather than compete: at expansion `,name` is a macro
/// parameter, and whatever survives expansion is a name the run looks up.
#[test]
fn a_macro_can_take_the_model_it_routes_to() {
    let oracle = ScriptedOracle::new(&[Some("A"), Some("B")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(
            r#"((~ on (m w) '(/ ,m ,w)) (-> (on ollama:first "one") (on ollama:second "two")))"#,
        )
        .unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(oracle.prompts().len(), 2);
}

/// A model choosing which model runs the next thing.
///
/// Routing decides WHERE a firing goes, never whether one happens, so the count
/// is still exactly what is written — cost readability is untouched. What does
/// change is that the page no longer says which model ran a subtree, so the
/// choice is emitted as an event and the trace answers what the source cannot.
#[test]
fn a_run_can_choose_its_own_correspondent_and_the_trace_says_so() {
    let oracle = ScriptedOracle::new(&[Some("ollama:llama3.2"), Some("answered")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= m ("which model should answer?") (/ ,m "the question"))"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    let routed: Vec<String> = run
        .events
        .iter()
        .filter_map(|event| match event {
            ExecutionEvent::ModelRouted { name, selector } => Some(format!("{name}={selector}")),
            _ => None,
        })
        .collect();
    assert_eq!(routed, vec!["m=ollama:llama3.2".to_string()]);
    // Two firings: the one that chose, and the one that was routed. Exactly
    // what is written.
    assert_eq!(oracle.prompts().len(), 2);
}

/// A name standing for nothing, or for something that is not a selector, is
/// refused. Routing silently to a model nobody named is how a run bills an
/// expensive backend without anyone having chosen it.
#[test]
fn a_route_to_nothing_is_refused_rather_than_guessed() {
    for (source, answers) in [
        (r#"(/ ,nope "q")"#, vec![Some("A")]),
        (
            r#"(= m ("which?") (/ ,m "q"))"#,
            vec![Some("not a model at all!!"), Some("A")],
        ),
    ] {
        let oracle = ScriptedOracle::new(&answers);
        let mut record = empty_record();
        let run = orchestrate(&parse(source).unwrap(), &mut record, &oracle);
        assert!(
            !run.diagnostics.is_empty(),
            "{source} should refuse: {:?}",
            run.diagnostics
        );
    }
}

#[test]
fn a_written_selector_still_reads_and_prints_as_written() {
    for source in [r#"(/ ollama:llama3.2 "q")"#, r#"(/ ,m "q")"#] {
        let parsed = parse(source).expect("parse");
        assert_eq!(rebis_lang::format(&parsed), source);
        assert_eq!(
            parse(&rebis_lang::format(&parsed)).expect("reparse"),
            parsed
        );
    }
    assert!(parse(r#"(/ , "q")"#).is_err(), "`,` needs a name");
}

/// The host has the last word on a model a run chose for itself.
///
/// A written selector is a person's decision and is never asked about. A
/// computed one is the program's, and a program that can pick its own backend
/// can pick an expensive one nobody agreed to.
#[test]
fn a_host_can_refuse_a_model_a_run_chose() {
    struct Frugal(ScriptedOracle);
    impl Oracle for Frugal {
        fn fire(&self, prompt: &str) -> Option<String> {
            self.0.fire(prompt)
        }
        fn permits_model(&self, model: &str) -> bool {
            model.starts_with("ollama:")
        }
    }

    // Allowed: the run picks something the host is willing to pay for.
    let cheap = Frugal(ScriptedOracle::new(&[
        Some("ollama:llama3.2"),
        Some("answered"),
    ]));
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= m ("which model?") (/ ,m "the question"))"#).unwrap(),
        &mut record,
        &cheap,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);

    // Refused: the run reached for something the host will not run.
    let dear = Frugal(ScriptedOracle::new(&[
        Some("openrouter:something/expensive"),
        Some("answered"),
    ]));
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= m ("which model?") (/ ,m "the question"))"#).unwrap(),
        &mut record,
        &dear,
    );
    assert!(
        run.diagnostics
            .iter()
            .any(|d| d.to_string().contains("will not route")),
        "the refusal should name the model: {:?}",
        run.diagnostics
    );
}

/// A selector written on the page is never put to the host — a person already
/// chose it, and asking would make the language second-guess its own source.
#[test]
fn a_written_selector_is_not_put_to_the_host() {
    struct RefusesEverything(ScriptedOracle);
    impl Oracle for RefusesEverything {
        fn fire(&self, prompt: &str) -> Option<String> {
            self.0.fire(prompt)
        }
        fn permits_model(&self, _model: &str) -> bool {
            false
        }
    }
    let oracle = RefusesEverything(ScriptedOracle::new(&[Some("answered")]));
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(/ openrouter:something/expensive "the question")"#).unwrap(),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
}
