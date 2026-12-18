//! Foundational `#` module graph, isolation, shadowing, and budget edge cases.

mod support;

use rebis_lang::{
    orchestrate_with_limits, orchestrate_with_runtime, parse, ExecutionEvent, ModuleName,
    RuntimeDiagnostic, RuntimeLimits,
};
use support::{empty_record, LiveModules, MemoryModules, ScriptedOracle};

fn run(
    source: &str,
    oracle: &ScriptedOracle,
    modules: &MemoryModules,
) -> rebis_lang::Orchestration {
    let mut record = empty_record();
    orchestrate_with_runtime(
        &parse(source).unwrap(),
        &mut record,
        oracle,
        modules,
        &mut |_| {},
    )
}

#[test]
fn direct_single_definition_module_is_valid() {
    let modules = MemoryModules::default().with("tool", r#"(~ run () "from module")"#);
    let oracle = ScriptedOracle::answers(&[Some("done")]);
    let result = run("((# tool) (run))", &oracle, &modules);
    assert_eq!(oracle.prompts(), ["from module"]);
    assert_eq!(result.output.as_deref(), Some("done"));
    assert!(result.diagnostics.is_empty());
}

#[test]
fn resolver_failure_is_distinct_from_a_missing_module() {
    let modules = MemoryModules::default().failing("remote", "permission denied");
    let result = run("(# remote)", &ScriptedOracle::default(), &modules);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ModuleLoadFailure {
            module: ModuleName::try_from("remote").unwrap(),
            message: "permission denied".to_string(),
        }]
    );

    let missing = run(
        "(# absent)",
        &ScriptedOracle::default(),
        &MemoryModules::default(),
    );
    assert_eq!(
        missing.diagnostics,
        [RuntimeDiagnostic::ModuleNotFound {
            module: ModuleName::try_from("absent").unwrap(),
        }]
    );
}

#[test]
fn module_parse_errors_preserve_the_module_identity() {
    let modules = MemoryModules::default().with("broken", "(~ f (x) x");
    let result = run("(# broken)", &ScriptedOracle::default(), &modules);
    assert!(matches!(
        result.diagnostics.as_slice(),
        [RuntimeDiagnostic::InvalidModule { module, message }]
            if module.as_str() == "broken" && message.contains("exactly one body")
    ));
}

#[test]
fn every_executable_top_level_module_shape_is_rejected_without_firing() {
    for (name, module_source) in [
        ("prompt", r#""execute""#),
        ("symbol", "symbol"),
        ("call", "(call)"),
        ("arrow", r#"(-> "a" "b")"#),
        ("square", r#"(["m"] "b")"#),
        ("mixed", r#"((~ ok () "body") "execute")"#),
    ] {
        let modules = MemoryModules::default().with(name, module_source);
        let oracle = ScriptedOracle::answers(&[Some("must not be used")]);
        let result = run(&format!("(# {name})"), &oracle, &modules);
        assert!(oracle.prompts().is_empty(), "module {name}");
        assert!(matches!(
            result.diagnostics.as_slice(),
            [RuntimeDiagnostic::InvalidModule { module, .. }] if module.as_str() == name
        ));
    }
}

#[test]
fn diamond_reexports_load_each_distinct_module_once() {
    let modules = MemoryModules::default()
        .with("base", "(~ identity (x) ',x)")
        .with("left", "((# base) (~ left (x) '(identity ,x)))")
        .with("right", "((# base) (~ right (x) '(identity ,x)))")
        .with("top", "((# left) (# right))");
    let oracle = ScriptedOracle::answers(&[Some("done")]);
    let result = run(r#"((# top) (left "work"))"#, &oracle, &modules);

    assert_eq!(oracle.prompts(), ["work"]);
    assert!(result.diagnostics.is_empty());
    let requests = modules.requests();
    for name in ["top", "left", "right", "base"] {
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.as_str() == name)
                .count(),
            1,
            "requests: {requests:?}"
        );
    }
}

#[test]
fn repeated_root_import_uses_cache_but_emits_each_lexical_load() {
    let modules = MemoryModules::default().with("tool", "(~ tool () 'ready)");
    let result = run("((# tool) (# tool))", &ScriptedOracle::default(), &modules);
    assert_eq!(modules.requests(), ["tool"]);
    let loaded: Vec<_> = result
        .events
        .iter()
        .filter(|event| matches!(event, ExecutionEvent::ModuleLoaded { .. }))
        .collect();
    assert_eq!(loaded.len(), 2);
}

#[test]
fn imported_and_local_shadowing_obeys_source_order() {
    let modules = MemoryModules::default().with("values", r#"(~ value () "module")"#);

    let local_last = ScriptedOracle::answers(&[Some("done")]);
    let result = run(
        r#"((# values) (~ value () "local") (value))"#,
        &local_last,
        &modules,
    );
    assert_eq!(local_last.prompts(), ["local"]);
    assert!(result.diagnostics.is_empty());

    let import_last = ScriptedOracle::answers(&[Some("done")]);
    let result = run(
        r#"((~ value () "local") (# values) (value))"#,
        &import_last,
        &modules,
    );
    assert_eq!(import_last.prompts(), ["module"]);
    assert!(result.diagnostics.is_empty());
}

#[test]
fn module_internal_shadowing_obeys_source_order() {
    let modules = MemoryModules::default()
        .with("old", r#"(~ value () "old")"#)
        .with(
            "new",
            r#"((# old) (~ value () "new") (~ expose () '(value)))"#,
        );
    let oracle = ScriptedOracle::answers(&[Some("done")]);
    let result = run("((# new) (expose))", &oracle, &modules);
    assert_eq!(oracle.prompts(), ["new"]);
    assert!(result.diagnostics.is_empty());
}

#[test]
fn exact_module_budget_allows_chain_and_next_distinct_load_fails() {
    let modules = MemoryModules::default()
        .with("a", "(# b)")
        .with("b", "(~ b () 'ok)")
        .with("c", "(~ c () 'ok)");
    let oracle = ScriptedOracle::default();
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse("((# a) (# c))").unwrap(),
        &mut record,
        &oracle,
        &modules,
        RuntimeLimits::standard().with_module_imports(2),
        &mut |_| {},
    );
    assert_eq!(modules.requests(), ["a", "b"]);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::ModuleLimit { limit: 2 }]
    );
    assert!(result.events.iter().any(|event| matches!(
        event,
        ExecutionEvent::ModuleLoaded { module, definitions: 1 } if module.as_str() == "a"
    )));
}

#[test]
fn cached_imports_do_not_consume_additional_module_budget() {
    let modules = MemoryModules::default().with("only", "(~ work () 'ok)");
    let mut record = empty_record();
    let result = orchestrate_with_limits(
        &parse("((# only) (# only) (# only))").unwrap(),
        &mut record,
        &ScriptedOracle::default(),
        &modules,
        RuntimeLimits::standard().with_module_imports(1),
        &mut |_| {},
    );
    assert_eq!(modules.requests(), ["only"]);
    assert!(result.diagnostics.is_empty());
}

#[test]
fn self_cycle_and_deep_cycle_report_the_minimal_ordered_cycle() {
    let self_cycle = MemoryModules::default().with("self", "(# self)");
    let result = run("(# self)", &ScriptedOracle::default(), &self_cycle);
    assert!(matches!(
        result.diagnostics.as_slice(),
        [RuntimeDiagnostic::ImportCycle { modules }]
            if modules.iter().map(ModuleName::as_str).collect::<Vec<_>>() == ["self", "self"]
    ));

    let deep_cycle = MemoryModules::default()
        .with("entry", "(# a)")
        .with("a", "(# b)")
        .with("b", "(# a)");
    let result = run("(# entry)", &ScriptedOracle::default(), &deep_cycle);
    assert!(matches!(
        result.diagnostics.as_slice(),
        [RuntimeDiagnostic::ImportCycle { modules }]
            if modules.iter().map(ModuleName::as_str).collect::<Vec<_>>() == ["a", "b", "a"]
    ));
}

#[test]
fn failed_module_compilation_exposes_no_partial_definitions() {
    let modules =
        MemoryModules::default().with("partial", r#"((~ leaked () "must not run") (# missing))"#);
    let oracle = ScriptedOracle::answers(&[Some("unexpected")]);
    let result = run("((# partial) (leaked))", &oracle, &modules);
    assert!(oracle.prompts().is_empty());
    assert!(matches!(
        result.diagnostics.as_slice(),
        [
            RuntimeDiagnostic::ModuleNotFound { module },
            RuntimeDiagnostic::UndefinedMacro { name },
        ] if module.as_str() == "missing" && name == "leaked"
    ));
}

#[test]
fn nested_lexical_import_does_not_leak_to_its_parent_scope() {
    let modules = MemoryModules::default().with("private", r#"(~ secret () "inside")"#);
    let oracle = ScriptedOracle::answers(&[Some("inside answer")]);
    let result = run("(((# private) (secret)) (secret))", &oracle, &modules);
    assert_eq!(oracle.prompts(), ["inside"]);
    assert_eq!(
        result.diagnostics,
        [RuntimeDiagnostic::UndefinedMacro {
            name: "secret".to_string()
        }]
    );
}

#[test]
fn a_macro_can_expand_to_a_lexical_import() {
    let modules = MemoryModules::default().with("tools", r#"(~ tool () "loaded")"#);
    let oracle = ScriptedOracle::answers(&[Some("done")]);
    let result = run("((~ load () '(# tools)) (load) (tool))", &oracle, &modules);
    assert_eq!(modules.requests(), ["tools"]);
    assert_eq!(oracle.prompts(), ["loaded"]);
    assert_eq!(result.output.as_deref(), Some("done"));
}

#[test]
fn module_cache_is_scoped_to_one_orchestration() {
    let modules = MemoryModules::default().with("tool", "(~ work () 'ok)");
    for _ in 0..2 {
        let result = run("(# tool)", &ScriptedOracle::default(), &modules);
        assert!(result.diagnostics.is_empty());
    }
    assert_eq!(modules.requests(), ["tool", "tool"]);
}

#[test]
fn import_only_modules_reexport_transitively() {
    let modules = MemoryModules::default()
        .with("empty-prelude", "(# no-exports)")
        .with("no-exports", "(# leaf)")
        .with("leaf", "(~ leaf () 'ok)");
    let result = run("(# empty-prelude)", &ScriptedOracle::default(), &modules);
    assert!(result.diagnostics.is_empty());
    assert!(result
        .events
        .iter()
        .any(|event| matches!(event, ExecutionEvent::ModuleLoaded { definitions: 1, .. })));
}

/// A module named twice inside one run — a program that re-imports at a
/// later point rather than a test loop calling `run` twice, unlike
/// [`module_cache_is_scoped_to_one_orchestration`] above — resolves only
/// once when nothing reports a change. [`ModuleResolver::fingerprint`]'s
/// default is a constant, so a resolver that never overrides it (every
/// resolver before this existed, [`MemoryModules`] included) keeps exactly
/// today's behaviour: compiled once per name, for the life of the run.
#[test]
fn a_module_named_twice_in_one_run_resolves_once_when_nothing_reports_a_change() {
    let modules = MemoryModules::default().with("tool", "(~ work () 'ok)");
    let result = run("((# tool) (# tool))", &ScriptedOracle::default(), &modules);
    assert!(result.diagnostics.is_empty());
    assert_eq!(modules.requests(), ["tool"]);
}

/// An [`Oracle`] that edits a [`LiveModules`] store from inside [`Oracle::fire`]
/// — standing in for a file changed by hand between two points in a run that
/// is still going, the case this whole mechanism exists for.
struct EditModuleOnFire<'a> {
    modules: &'a LiveModules,
    name: &'a str,
    new_source: &'a str,
}

impl rebis_lang::Oracle for EditModuleOnFire<'_> {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.modules.set(self.name, self.new_source);
        Some(prompt.to_string())
    }

    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        Ok(self.fire(prompt))
    }
}

/// The mechanism the whole feature rests on: a module edited while a program
/// is still running is picked up on that program's own next `(# name)` of
/// it — no restart, no explicit reload call, nothing the host has to signal
/// beyond answering [`ModuleResolver::fingerprint`] honestly.
///
/// The import has to sit inside a macro invoked twice, not beside a second
/// `(# tool)` written flat in the same group: a group hoists every `Import`
/// and `Function` among its immediate children into scope in one pass, ALL
/// of it, before any of the group's calls execute — so two `(# tool)`s
/// written side by side both resolve before either `(run)` beside them ever
/// fires, and nothing could edit the module between them. `(round)` called
/// twice is the shape a real program actually has: `main.rebis`'s own round
/// macro re-imports at its own top on each of its own separate expansions,
/// which is what lets an edit made between two rounds reach the second one.
///
/// `(run)`'s own prompt is what plays the edit: firing it changes `tool` out
/// from under the second round's import, so that round's `(run)` — same
/// call, same name, no macro redefined in the SOURCE the test wrote —
/// answers the NEW body's prompt. A host watching real files gets this for
/// free by reporting a modification time or a content hash from
/// `fingerprint`; nothing else about how a program is written has to change
/// for it to benefit.
#[test]
fn a_module_edited_between_two_rounds_is_recompiled_on_the_next_ones_import() {
    let modules = LiveModules::default().with("tool", r#"(~ run () "first")"#);
    let oracle = EditModuleOnFire {
        modules: &modules,
        name: "tool",
        new_source: r#"(~ run () "second")"#,
    };
    let mut record = empty_record();
    let result = rebis_lang::orchestrate_with_runtime(
        &parse("((~ round () '((# tool) (run))) (round) (round))").unwrap(),
        &mut record,
        &oracle,
        &modules,
        &mut |_| {},
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    // `tool` is resolved again on the second round's import rather than
    // answered from the first round's now-stale cache entry.
    assert_eq!(modules.requests(), ["tool", "tool"]);
    // The two firings PROVE the second round reached the edited body: the
    // `first`/`second` distinction lives only in the module the two rounds'
    // imports resolved, never in the identical `(round)` call written twice.
    assert_eq!(
        result
            .firings
            .iter()
            .filter_map(|firing| firing.answer.clone())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
}

#[test]
fn checked_resolution_reports_missing_unreadable_and_malformed_modules() {
    use rebis_lang::resolve_modules_checked;
    let modules = MemoryModules::default()
        .failing("unreadable", "permission denied")
        .with("broken", "(~ f (x) x")
        .with("executable", "((~ f (x) x) |1|)");
    for name in ["absent", "unreadable", "broken", "executable"] {
        let expr = parse(&format!("(# {name})")).unwrap();
        let errors = resolve_modules_checked(&expr, &modules).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        match (&errors[0], name) {
            (RuntimeDiagnostic::ModuleNotFound { module }, "absent")
            | (RuntimeDiagnostic::ModuleLoadFailure { module, .. }, "unreadable")
            | (RuntimeDiagnostic::InvalidModule { module, .. }, "broken" | "executable") => {
                assert_eq!(module.as_str(), name);
            }
            _ => panic!("unexpected diagnostics: {errors:?}"),
        }
    }
}

#[test]
fn checked_resolution_bounds_cycles_and_distinct_loads() {
    use rebis_lang::{resolve_modules_checked, MAX_MODULE_IMPORTS};
    let modules = MemoryModules::default()
        .with("a", "(# b)")
        .with("b", "(# a)");
    let errors = resolve_modules_checked(&parse("(# a)").unwrap(), &modules).unwrap_err();
    assert!(
        matches!(&errors[..], [RuntimeDiagnostic::ImportCycle { modules }]
        if modules.iter().map(ModuleName::as_str).collect::<Vec<_>>() == ["a", "b", "a"])
    );

    for length in [MAX_MODULE_IMPORTS, MAX_MODULE_IMPORTS + 1] {
        let mut modules = MemoryModules::default();
        for index in 0..length {
            let source = if index + 1 == length {
                "(~ identity (x) x)".to_string()
            } else {
                format!("(# m{})", index + 1)
            };
            modules = modules.with(&format!("m{index}"), &source);
        }
        let result = resolve_modules_checked(&parse("(# m0)").unwrap(), &modules);
        assert_eq!(result.is_ok(), length == MAX_MODULE_IMPORTS);
        if let Err(errors) = result {
            assert_eq!(
                errors,
                [RuntimeDiagnostic::ModuleLimit {
                    limit: MAX_MODULE_IMPORTS
                }]
            );
        }
        assert_eq!(modules.requests().len(), MAX_MODULE_IMPORTS);
    }
}

#[test]
fn checked_resolution_exposes_transitive_contracts_and_embedded_std() {
    use rebis_lang::{resolve_modules_checked, typecheck};
    let modules = MemoryModules::default()
        .with(
            "types",
            "(_ UnitAlias 1) (_ typed UnitAlias UnitAlias) (~ typed (x) x)",
        )
        .with("bridge", "(# types)");
    for (argument, valid) in [("(__ 1 (.))", true), ("(__ $ \"wrong\")", false)] {
        let source = format!("(# std/control) (# bridge) (typed {argument})");
        let resolved = resolve_modules_checked(&parse(&source).unwrap(), &modules).unwrap();
        assert_eq!(typecheck(&resolved).is_empty(), valid);
    }
}
