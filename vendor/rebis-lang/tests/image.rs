//! Live images: compiled modules, checked programs and global definitions
//! shared across runs, and changes accepted while a program runs.

mod support;

use rebis_lang::{parse, Image, Oracle, Record};
use std::cell::RefCell;
use support::{empty_record, LiveModules, MemoryModules, ScriptedOracle};

/// Answers every prompt with the prompt itself, and records what fired.
#[derive(Default)]
struct Echo(RefCell<Vec<String>>);
impl Oracle for Echo {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.0.borrow_mut().push(prompt.to_string());
        Some(prompt.to_string())
    }
}
impl Echo {
    fn fired(&self) -> Vec<String> {
        self.0.borrow().clone()
    }
}

fn run(
    image: &Image,
    source: &str,
    oracle: &impl Oracle,
    modules: &impl rebis_lang::ModuleResolver,
) -> rebis_lang::Orchestration {
    image.run(
        &parse(source).unwrap(),
        &mut empty_record(),
        oracle,
        modules,
    )
}

#[test]
fn an_image_answers_exactly_what_a_plain_run_answers() {
    let modules = MemoryModules::default().with(
        "tool",
        r#"((~ greet (who) ($ "hello " who)) (~ twice (x) (-> x x)))"#,
    );
    let image = Image::new();
    for source in [
        r#"((# tool) (greet "Ana"))"#,
        r#"((# tool) (twice "draft"))"#,
        r#"((# tool) (["pick"] (greet "a") (greet "b")))"#,
    ] {
        let plain_oracle = Echo::default();
        let plain = rebis_lang::orchestrate_with_runtime(
            &parse(source).unwrap(),
            &mut empty_record(),
            &plain_oracle,
            &modules,
            &mut |_| {},
        );
        for _ in 0..3 {
            let oracle = Echo::default();
            let imaged = run(&image, source, &oracle, &modules);
            assert_eq!(imaged.output, plain.output, "{source}");
            assert_eq!(oracle.fired(), plain_oracle.fired(), "{source}");
            assert_eq!(imaged.diagnostics, plain.diagnostics, "{source}");
        }
    }
}

#[test]
fn a_module_is_compiled_once_and_a_check_is_reused() {
    let modules = LiveModules::default().with("tool", r#"(~ run () "from module")"#);
    let image = Image::new();
    for _ in 0..5 {
        let oracle = ScriptedOracle::answers(&[Some("done")]);
        let result = run(&image, "((# tool) (run))", &oracle, &modules);
        assert_eq!(result.output.as_deref(), Some("done"));
    }
    assert_eq!(modules.requests(), ["tool"], "the source was read once");
    let stats = image.stats();
    assert_eq!(stats.modules_compiled, 1);
    assert!(stats.modules_reused >= 4);
    assert_eq!(stats.programs_checked, 1);
    assert_eq!(stats.checks_reused, 4);
}

#[test]
fn an_edited_module_is_recompiled_on_its_next_reference() {
    let modules = LiveModules::default().with("tool", r#"(~ run () "old body")"#);
    let image = Image::new();
    let first = Echo::default();
    run(&image, "((# tool) (run))", &first, &modules);
    modules.set("tool", r#"(~ run () "new body")"#);
    let second = Echo::default();
    run(&image, "((# tool) (run))", &second, &modules);
    assert_eq!(first.fired(), ["old body"]);
    assert_eq!(second.fired(), ["new body"]);
    assert!(image.forget_module(&"tool".try_into().unwrap()));
}

#[test]
fn a_global_definition_is_late_bound_and_can_be_replaced() {
    let image = Image::new();
    let modules = MemoryModules::default();
    let defined = image.define(r#"(~ greet (who) ($ "hello " who))"#).unwrap();
    assert_eq!(defined[0].name, "greet");
    assert!(!defined[0].replaced);
    let oracle = Echo::default();
    run(&image, r#"(greet "Ana")"#, &oracle, &modules);
    let again = image
        .define(r#"(~ greet (who) ($ "good evening " who))"#)
        .unwrap();
    assert!(again[0].replaced);
    run(&image, r#"(greet "Ana")"#, &oracle, &modules);
    assert_eq!(oracle.fired(), ["hello Ana", "good evening Ana"]);
    assert_eq!(image.definitions(), ["greet"]);
    assert_eq!(
        image.source_of("greet").as_deref(),
        Some(r#"(~ greet (who) ($ "good evening " who))"#)
    );
    assert!(image.undefine("greet"));
    let result = run(&image, r#"(greet "Ana")"#, &Echo::default(), &modules);
    assert!(
        !result.diagnostics.is_empty(),
        "an undefined name is reported"
    );
}

/// The Common Lisp property: redefine a function while a program that calls it
/// is running, and the program's NEXT call uses the new definition.
#[test]
fn a_redefinition_reaches_a_running_program_at_its_next_call() {
    struct Redefining<'a> {
        image: &'a Image,
        fired: RefCell<Vec<String>>,
    }
    impl Oracle for Redefining<'_> {
        fn fire(&self, prompt: &str) -> Option<String> {
            self.fired.borrow_mut().push(prompt.to_string());
            if prompt == "step one" {
                // Someone changes the image while this run is in progress.
                self.image
                    .define(r#"(~ step (n) ($ "revised step " n))"#)
                    .unwrap();
            }
            Some("ok".into())
        }
    }
    let image = Image::new();
    image.define(r#"(~ step (n) ($ "step " n))"#).unwrap();
    let oracle = Redefining {
        image: &image,
        fired: RefCell::new(Vec::new()),
    };
    run(
        &image,
        r#"((step "one") (step "two"))"#,
        &oracle,
        &MemoryModules::default(),
    );
    assert_eq!(*oracle.fired.borrow(), ["step one", "revised step two"]);
}

#[test]
fn a_program_shadows_its_image_and_an_image_accepts_only_definitions() {
    let image = Image::new();
    image.define(r#"(~ greet (who) ($ "image " who))"#).unwrap();
    let oracle = Echo::default();
    run(
        &image,
        r#"((~ greet (who) ($ "local " who)) (greet "Ana"))"#,
        &oracle,
        &MemoryModules::default(),
    );
    assert_eq!(oracle.fired(), ["local Ana"]);
    let modules = MemoryModules::default().with("tool", r#"(~ greet (who) ($ "imported " who))"#);
    let imported = run(
        &image,
        r#"((# tool) (greet "Ana"))"#,
        &Echo::default(),
        &modules,
    );
    assert_eq!(imported.output.as_deref(), Some("imported Ana"));
    assert!(imported.diagnostics.is_empty());
    assert!(image.define(r#""a prompt is an effect""#).is_err());
    assert!(image.define(r#"((~ ok () "x") "and an effect")"#).is_err());
    assert_eq!(
        image.definitions(),
        ["greet"],
        "a refused source installs nothing"
    );
    assert!(image.define("(~ broken (").is_err());
}

#[test]
fn an_image_record_carries_every_compiled_module_source() {
    let modules = MemoryModules::default().with("tool", r#"(~ run () "from module")"#);
    let image = Image::new();
    run(
        &image,
        "((# tool) (run))",
        &ScriptedOracle::answers(&[Some("x")]),
        &modules,
    );
    let record: Record = image.record();
    assert!(record
        .context()
        .entries()
        .iter()
        .any(|entry| entry.text().contains("from module")));
}

#[test]
fn same_compares_texts_exactly_and_quantities_as_quantities() {
    let image = Image::new();
    image.define(r"(~ same (a b) '|([same] ,a ,b)|)").unwrap();
    for (source, expected) in [
        (r#"(% (same "nothing" "nothing") "Y" "N")"#, "Y"),
        (r#"(% (same "nothing" "something") "Y" "N")"#, "N"),
        (r#"(% (same "" "") "Y" "N")"#, "Y"),
        (r#"(% (same "a" "A") "Y" "N")"#, "N"),
        (r#"(% (same "a " "a") "Y" "N")"#, "N"),
        (r#"(% (same 2 4/2) "Y" "N")"#, "Y"),
        (r#"(% (same "2" "4/2") "Y" "N")"#, "Y"),
        (r#"(% (same 2 "two") "Y" "N")"#, "N"),
        (r#"(% |([same] '(1 2) '(1 2))| "Y" "N")"#, "Y"),
    ] {
        let oracle = Echo::default();
        let result = run(&image, source, &oracle, &MemoryModules::default());
        assert!(
            result.diagnostics.is_empty(),
            "{source}: {:?}",
            result.diagnostics
        );
        assert_eq!(oracle.fired(), [expected], "{source}");
    }
    let unchanged = run(
        &image,
        r#"([same] "a" "a")"#,
        &Echo::default(),
        &MemoryModules::default(),
    );
    let plain = rebis_lang::orchestrate_with_runtime(
        &parse(r#"([same] "a" "a")"#).unwrap(),
        &mut empty_record(),
        &Echo::default(),
        &MemoryModules::default(),
        &mut |_| {},
    );
    assert_eq!(unchanged.diagnostics, plain.diagnostics);
    assert_eq!(unchanged.output, plain.output);
}

#[test]
fn transitive_imports_are_reused_and_invalidated_together() {
    let modules = LiveModules::default()
        .with("outer", "(# inner)")
        .with("inner", r#"(~ greet () "old")"#);
    let image = Image::new();
    for _ in 0..3 {
        let result = run(&image, "((# outer) (greet))", &Echo::default(), &modules);
        assert_eq!(result.output.as_deref(), Some("old"));
        assert!(result.diagnostics.is_empty());
    }
    assert_eq!(modules.requests(), ["outer", "inner"]);
    assert_eq!(image.stats().programs_checked, 1);
    assert_eq!(image.stats().checks_reused, 2);
    modules.set("inner", r#"(~ greet () "new")"#);
    let result = run(&image, "((# outer) (greet))", &Echo::default(), &modules);
    assert_eq!(result.output.as_deref(), Some("new"));
    assert_eq!(image.stats().programs_checked, 2);
    assert!(image.forget_module(&"inner".try_into().unwrap()));
    assert!(
        image.modules().is_empty(),
        "forgetting a dependency invalidates its exports"
    );
}

#[test]
fn only_the_compiling_run_archives_module_sources() {
    let source = r#"(~ greet () "module source marker")"#;
    let modules = MemoryModules::default().with("tool", source);
    let image = Image::new();
    let expr = parse("((# tool) (greet))").unwrap();
    for cold in [true, false] {
        let mut record = empty_record();
        image.run(&expr, &mut record, &Echo::default(), &modules);
        assert_eq!(
            record
                .context()
                .entries()
                .iter()
                .any(|entry| entry.text() == source),
            cold
        );
    }
}

#[test]
fn cached_modules_do_not_spend_the_import_budget() {
    struct NoInput;
    impl rebis_lang::Inlet for NoInput {
        fn ask(&self, _: Option<&str>) -> Option<rebis_lang::Received> {
            None
        }
    }
    let modules = MemoryModules::default().with("tool", r#"(~ greet () "hello")"#);
    let image = Image::new();
    let expr = parse("((# tool) (greet))").unwrap();
    let limited = |image: &Image| {
        image.run_with_inlet(
            &expr,
            &mut empty_record(),
            &Echo::default(),
            &modules,
            &NoInput,
            rebis_lang::RuntimeLimits::standard().with_module_imports(0),
            &mut |_| {},
        )
    };
    assert!(!limited(&image).diagnostics.is_empty());
    assert_eq!(
        image
            .run(&expr, &mut empty_record(), &Echo::default(), &modules)
            .output
            .as_deref(),
        Some("hello")
    );
    let warm = limited(&image);
    assert!(warm.diagnostics.is_empty(), "{:?}", warm.diagnostics);
    assert_eq!(warm.output.as_deref(), Some("hello"));
}

#[test]
fn runtime_import_declarations_are_checked_on_later_top_level_imports() {
    let modules = MemoryModules::default().with("tool", "((~ f (x) x) (_ f A B))");
    let image = Image::new();
    run(
        &image,
        "((~ load () (# tool)) (load))",
        &Echo::default(),
        &modules,
    );
    let source = "((# tool) (f 'x))";
    let plain = rebis_lang::orchestrate_with_runtime(
        &parse(source).unwrap(),
        &mut empty_record(),
        &Echo::default(),
        &modules,
        &mut |_| {},
    );
    assert!(!plain.diagnostics.is_empty());
    let imaged = run(&image, source, &Echo::default(), &modules);
    assert_eq!(imaged.diagnostics, plain.diagnostics);
}
