//! A Pleroma kept in a repository, end to end through the same commands the
//! shell runs: init, check, test, up (twice), and a project built on another.

use std::path::{Path, PathBuf};

use kaos_universe::command::{run, Ink};
use kaos_universe::root::Root;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kaos-project-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn in_project<T>(dir: &Path, f: impl FnOnce() -> T) -> T {
    Root::Project(dir.to_path_buf()).scoped(f)
}

fn say(args: &[&str]) -> Result<String, String> {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
    run(&args, Ink::plain())
}

#[test]
fn a_new_project_checks_tests_and_comes_up_converging() {
    let base = scratch("fresh");
    let dir = base.join("acme");
    std::fs::create_dir_all(&dir).unwrap();
    Root::init(&dir, "Acme").unwrap();

    in_project(&dir, || {
        let checked = say(&["check"]).unwrap_or_else(|report| panic!("{report}"));
        assert!(checked.contains("everything checks"), "{checked}");
        let tested = say(&["test"]).unwrap_or_else(|report| panic!("{report}"));
        assert!(tested.contains("1 passed · 0 failed"), "{tested}");

        let up = say(&["up"]).unwrap_or_else(|report| panic!("{report}"));
        assert!(up.contains("8 rite(s) · 8 applied"), "{up}");
        let again = say(&["up"]).unwrap();
        assert!(
            again.contains("0 rite(s)"),
            "nothing drifted, nothing planned: {again}"
        );

        let gods = say(&["gods"]).unwrap();
        assert!(
            gods.contains("Builder") && gods.contains("Reviewer"),
            "{gods}"
        );
        assert!(say(&["root"]).unwrap().contains("project"));
    });
    // Everything the project did stayed inside it.
    assert!(dir.join(".pleroma/state/god/.universe").is_dir());
    let founded = std::fs::read_dir(dir.join(".pleroma/state/god"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("workspace.json").is_file())
        .count();
    assert_eq!(founded, 1, "one God, in the project's own state");
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_failing_test_and_a_mistyped_module_fail_the_commands() {
    let base = scratch("broken");
    let dir = base.join("broken");
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root::init(&dir, "Broken").unwrap();
    let meta = root.meta().unwrap();
    std::fs::write(
        meta.join("modules/broken/wrong.rebis"),
        "((# pleroma)\n (~ misfile (name) (set-watch (decree name \"Ship tests.\") \"600\" \"Check.\")))",
    )
    .unwrap();
    std::fs::write(
        meta.join("tests/wrong.rebis"),
        "((test \"too few rites\" '(crew \"X\" \"y\") '((expect-rites \"emanate\" \"5\"))))",
    )
    .unwrap();
    in_project(&dir, || {
        let check = say(&["check"]).unwrap_err();
        assert!(
            check.contains("wrong.rebis") && check.contains("type mismatch"),
            "{check}"
        );
        let tests = say(&["test"]).unwrap_err();
        assert!(
            tests.contains("expected 5 emanate rite(s), planned 2"),
            "{tests}"
        );
        assert!(tests.contains("1 passed · 1 failed"), "{tests}");
    });
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn a_project_builds_on_another_projects_modules() {
    let base = scratch("layered");
    let shared = base.join("shared");
    let app = base.join("app");
    for dir in [&shared, &app] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let shared_root = Root::init(&shared, "Shared").unwrap();
    std::fs::write(
        shared_root.meta().unwrap().join("modules/shared/ops.rebis"),
        "((# pleroma)\n (_ on-call ([OnCall] Name Text) Archon)\n (~ on-call (name service)\n   (in-archon (enthrone name ($ \"Keep \" service \" up.\"))\n     ((watcher \"Pager\" \"600\" ($ \"Check \" service \".\"))))))",
    )
    .unwrap();
    let app_root = Root::init(&app, "App").unwrap();
    std::fs::write(
        app_root.manifest().unwrap(),
        "((project \"app\" \"The app.\") (depends \"shared\" \"../shared\"))",
    )
    .unwrap();
    std::fs::write(
        app_root.rituals().unwrap().join("main.rebis"),
        "((# shared/ops) (on-call \"Ops\" \"the API\"))",
    )
    .unwrap();
    in_project(&app, || {
        let plan = say(&["plan", "main"]).unwrap_or_else(|report| panic!("{report}"));
        assert!(plan.contains("enthrone archon \"Ops\""), "{plan}");
        assert!(plan.contains("set Pager to watch"), "{plan}");
        // The dependency's modules are importable; its Gods are not here.
        assert!(!say(&["gods"]).unwrap().contains("Pager"));
    });
    // And the machine's collection is not consulted by a project that did not
    // ask for it: a module only the collection has is simply missing.
    in_project(&app, || {
        std::fs::write(
            app_root.rituals().unwrap().join("collection.rebis"),
            "((# forge/repair) (crew \"x\" \"y\"))",
        )
        .unwrap();
        let refused = say(&["plan", "collection"]).unwrap_err();
        assert!(refused.contains("forge/repair"), "{refused}");
    });
    std::fs::remove_dir_all(&base).ok();
}

/// The examples in the repository are projects like any other, and must stay
/// true: copied somewhere fresh, both check and every test passes.
#[test]
fn the_example_pleromas_check_and_pass_their_own_tests() {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().filter_map(Result::ok) {
            let path = entry.path();
            if path.file_name().is_some_and(|name| name == "state") {
                continue;
            }
            let target = to.join(entry.file_name());
            if path.is_dir() {
                copy(&path, &target);
            } else {
                std::fs::copy(&path, &target).unwrap();
            }
        }
    }
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/pleroma");
    let base = scratch("examples");
    copy(&examples, &base);
    for project in ["platform", "bookshop"] {
        in_project(&base.join(project), || {
            let checked = say(&["check"]).unwrap_or_else(|report| panic!("{project}: {report}"));
            assert!(
                checked.contains("everything checks"),
                "{project}: {checked}"
            );
            let tested = say(&["test"]).unwrap_or_else(|report| panic!("{project}: {report}"));
            assert!(tested.contains(" 0 failed"), "{project}: {tested}");
        });
    }
    in_project(&base.join("bookshop"), || {
        let up = say(&["up"]).unwrap_or_else(|report| panic!("{report}"));
        assert!(up.contains("applied"), "{up}");
        let gods = say(&["gods"]).unwrap();
        for team in ["Catalogue", "Checkout", "Search"] {
            assert!(gods.contains(team), "{team} in {gods}");
        }
        assert!(
            say(&["up"]).unwrap().contains("0 rite(s)"),
            "the declared world converges"
        );
    });
    std::fs::remove_dir_all(&base).ok();
}
