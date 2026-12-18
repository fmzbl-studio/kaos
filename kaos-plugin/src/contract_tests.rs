//! Release checks that also exercise the files we ship to plugin authors.
use crate::{registry::Registry, Plugin};
use rebis_lang::Record;
use std::fs;

#[test]
fn arbitrary_recursion_and_higher_order_programs() {
    let p = Plugin::install(
        r#"(plugin "machine"
        (hook run (n)
          (define (repeat f count x)
            (if (= count 0) x (repeat f (- count 1) (f x))))
          (repeat (lambda (x) (+ x 2)) (string->number n) 1)))"#,
        Record::from_texts::<&str>(&[]),
    )
    .unwrap();
    assert_eq!(
        p.invoke_text("run", &["1000".into()], false)
            .unwrap()
            .unwrap(),
        "2001"
    );
}

#[test]
fn a_reviewed_operation_retains_its_data_and_respects_configuration() {
    let root = std::env::temp_dir().join(format!("kaos-work-request-{}", std::process::id()));
    let r = Registry::new(&root);
    r.install(include_str!("../../examples/plugins/work-requests.scm"))
        .unwrap();
    let name = "work-requests";
    assert!(r
        .configure(name, [("typo".into(), "ignored".into())].into())
        .is_err());
    r.configure(name, [("prefix".into(), "Plan".into())].into())
        .unwrap();
    let p = r.load(name).unwrap();
    let request = "an \"example\" (quote do-nothing)";
    let id = p
        .invoke_text("draft", &[request.into()], false)
        .unwrap()
        .unwrap();
    let action = r.actions(name).unwrap().pop().unwrap();
    assert_eq!(action.id, id);
    assert_eq!(action.status, "pending");
    assert_eq!(action.connector, "kaos-app");
    let op: serde_json::Value = serde_json::from_str(&action.payload).unwrap();
    assert_eq!(op["op"], "run.start");
    let source = op["source"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<String>(source).unwrap(),
        format!("Plan: {request}")
    );
    r.configure(name, Default::default()).unwrap();
    assert_ne!(r.settings(name).unwrap()["prefix"], "Plan");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn no_app_authority_via_a_generic_connector() {
    for (capability, body) in [
        ("propose", r#"(kaos/propose "kaos-app" "{}")"#),
        ("propose", r#"(kaos/app "{}")"#),
        ("app", r#"(kaos/app "{\"op\":\"plugin.install\"}")"#),
    ] {
        let source =
            format!(r#"(plugin "invalid" (capability {capability}) (hook test () {body}))"#);
        let p = Plugin::install(&source, Record::from_texts::<&str>(&[])).unwrap();
        assert!(p.fire("test", &[]).is_err());
    }
}

#[test]
fn a_schedule_reads_the_event_written_by_another_instance() {
    let root = std::env::temp_dir().join(format!("kaos-shift-{}", std::process::id()));
    let r = Registry::new(&root);
    r.install(include_str!("../../examples/plugins/shift-report.scm"))
        .unwrap();
    for job in ["A", "B"] {
        r.load("shift-report")
            .unwrap()
            .invoke_text("on-complete", &[job.into()], false)
            .unwrap();
    }
    r.tick().unwrap();
    assert!(r.tick().unwrap().is_empty());
    assert_eq!(
        r.actions("shift-report").unwrap()[0].payload,
        "Operations completed 2 jobs. Last job: B"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn author_guide_manifests_compile_and_handoff_only_queues_installed_data() {
    let guide = include_str!("../../docs/PLUGINS.md");
    let mut checked = Vec::new();
    for block in guide.split("```scheme\n").skip(1) {
        let source = block.split_once("\n```").unwrap().0;
        if !source.starts_with("(plugin ") {
            continue;
        }
        let manifest = crate::check(source).unwrap();
        checked.push(manifest.name.clone());
        if manifest.name != "handoff" {
            continue;
        }
        let trial = Plugin::install(source, Record::from_texts::<&str>(&[])).unwrap();
        trial
            .invoke_text("on-complete", &["A".into()], false)
            .unwrap();
        let root = std::env::temp_dir().join(format!("kaos-guide-{}", std::process::id()));
        let registry = Registry::new(&root);
        registry.install(source).unwrap();
        registry
            .configure("handoff", [("team".into(), "Dispatch".into())].into())
            .unwrap();
        registry
            .load("handoff")
            .unwrap()
            .invoke_text("on-complete", &["B".into()], false)
            .unwrap();
        registry.tick().unwrap();
        let actions = registry.actions("handoff").unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(
            actions[0].payload,
            "Dispatch finished 1 jobs. Last job was B"
        );
        fs::remove_dir_all(root).unwrap();
    }
    assert_eq!(
        checked,
        ["shout", "number-lines", "commit-check", "handoff", "repeat"]
    );
}

#[test]
fn showcase_search_and_automaton_run_entirely_in_scheme() {
    for (source, hook, inputs, expected) in [
        (
            include_str!("../../examples/plugins/route-lab.scm"),
            "solve",
            ["A1", "J1A9J9"],
            "34 blocks | A1 > J1 > J9 > A9 > A1",
        ),
        (
            include_str!("../../examples/plugins/cell-studio.scm"),
            "grow",
            ["90", "4"],
            "...#...\n..#.#..\n.#...#.\n#.#.#.#",
        ),
    ] {
        let plugin = Plugin::install(source, Record::from_texts::<&str>(&[])).unwrap();
        assert_eq!(
            plugin
                .invoke_text(hook, &inputs.map(String::from), false)
                .unwrap()
                .as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn incident_desk_deduplicates_and_correlates_recovery() {
    let root = std::env::temp_dir().join(format!("kaos-incidents-{}", std::process::id()));
    let registry = Registry::new(&root);
    let name = "incident-desk";
    registry
        .install(include_str!("../../examples/plugins/incident-desk.scm"))
        .unwrap();
    let plugin = registry.load(name).unwrap();
    let invoke = |hook: &str, args: &[&str]| {
        plugin
            .invoke_text(
                hook,
                &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                false,
            )
            .unwrap()
            .unwrap()
    };
    for (service, expected) in [
        ("api", "failure 1"),
        ("db", "failure 1"),
        ("api", "failure 2"),
        ("api", "alert queued"),
        ("api", "already open"),
    ] {
        assert_eq!(invoke("on-health", &[service, "fail"]), expected);
    }
    let alert = invoke("status", &["api"]);
    let proposal = invoke("investigate", &["api"]);
    assert_eq!(invoke("on-health", &["api", "ok"]), "recovery queued");
    assert_eq!(invoke("status", &["api"]), "clear");
    assert_eq!(invoke("investigate", &["api"]), "No open incident");
    let actions = registry.actions(name).unwrap();
    assert_eq!(actions.len(), 3);
    assert!(actions.iter().all(|a| a.status == "pending"));
    assert_eq!(actions[0].id, alert);
    assert_eq!(actions[1].id, proposal);
    assert_eq!(actions[1].connector, "kaos-app");
    assert!(actions[2].payload.contains(&alert));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn concurrent_settings_merge_and_invalid_edits_preserve_saved_values() {
    let root = std::env::temp_dir().join(format!("kaos-setting-edits-{}", std::process::id()));
    let registry = Registry::new(&root);
    let name = "cell-studio";
    registry
        .install(include_str!("../../examples/plugins/cell-studio.scm"))
        .unwrap();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for (key, value) in [("live", "X"), ("empty", "-")] {
            let (registry, barrier) = (&registry, &barrier);
            scope.spawn(move || {
                barrier.wait();
                registry.set_setting(name, key, value).unwrap();
            });
        }
    });
    assert!(registry.set_setting(name, "bad", "ignored").is_err());
    assert!(registry
        .set_setting(name, "live", &"x".repeat(4097))
        .is_err());
    let render = || {
        registry
            .load(name)
            .unwrap()
            .invoke_text("grow", &["90".into(), "2".into()], false)
            .unwrap()
            .unwrap()
    };
    assert_eq!(render(), "-X-\nX-X");
    registry.set_setting(name, "live", "#").unwrap();
    assert_eq!(render(), "-#-\n#-#");
    registry.configure(name, Default::default()).unwrap();
    assert_eq!(render(), ".#.\n#.#");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn programming_workshop_runs_the_distributed_checker() {
    let source = include_str!("../../examples/plugins/commit-check.scm");
    let guide = include_str!("../../docs/PLUGIN_WORKSHOP.md");
    let manifests: Vec<_> = guide
        .split("```scheme\n")
        .skip(1)
        .map(|block| block.split_once("\n```").unwrap().0)
        .collect();
    assert_eq!(manifests.len(), 2);
    crate::check(manifests[0]).unwrap();
    assert_eq!(manifests[1], source.trim_end());
    let root = std::env::temp_dir().join(format!("kaos-checker-{}", std::process::id()));
    let reg = Registry::new(&root);
    reg.install(source).unwrap();
    let p = reg.load("commit-check").unwrap();
    let check = |title: &str| {
        p.invoke_text("check", &[title.into()], false)
            .unwrap()
            .unwrap()
    };
    assert_eq!(check("Fix login"), "OK");
    reg.set_setting("commit-check", "prefix", "APP-").unwrap();
    reg.set_setting("commit-check", "limit", "20").unwrap();
    for (title, expected) in [
        ("Fix login", "Start with APP-"),
        ("APP-1234567890123456", "OK"),
        ("APP-12345678901234567", "Over limit by 1"),
        ("APP-", "Add a summary after the prefix"),
        ("APP-42\nBody", "Use one line without tabs"),
        ("APP-42 ", "Remove spaces at the edges"),
    ] {
        assert_eq!(check(title), expected);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn programming_tools_handle_cycles_ties_and_bad_input() {
    for (source, hook, cases) in [
        (
            include_str!("../../examples/plugins/change-impact.scm"),
            "trace",
            [
                (
                    "core",
                    "ui core\napp ui\ncore app\napp core\nui core",
                    "core\ncore -> ui\ncore -> app",
                ),
                (
                    "core",
                    "bad",
                    "Expected one consumer dependency pair per line",
                ),
            ],
        ),
        (
            include_str!("../../examples/plugins/test-shards.scm"),
            "plan",
            [
                (
                    "2",
                    "20 A\n20 B\n40 C\n1 D",
                    "Worker 1 | 41 ms\n  C\n  D\nWorker 2 | 40 ms\n  A\n  B",
                ),
                (
                    "2",
                    "0 bad",
                    "Expected positive milliseconds and a test name per line",
                ),
            ],
        ),
    ] {
        let p = Plugin::install(source, Record::from_texts::<&str>(&[])).unwrap();
        for (a, b, expected) in cases {
            assert_eq!(
                p.invoke_text(hook, &[a.into(), b.into()], false)
                    .unwrap()
                    .unwrap(),
                expected
            );
        }
    }
}

#[test]
fn reducer_resumes_and_rejects_stale_verdicts() {
    let root = std::env::temp_dir().join(format!("kaos-reducer-{}", std::process::id()));
    let reg = Registry::new(&root);
    reg.install(include_str!("../../examples/plugins/case-reducer.scm"))
        .unwrap();
    let run = |hook: &str, args: &[&str]| {
        reg.load("case-reducer")
            .unwrap()
            .invoke_text(
                hook,
                &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                false,
            )
            .unwrap()
            .unwrap()
    };
    let old = run("start", &["previous"]);
    let mut step = run("start", &["junk\r\nA\r\nunused\r\nB"]);
    assert!(run("verdict", &[&old, "fail"]).starts_with("Stale step"));
    assert_eq!(run("status", &[]), step);
    for _ in 0..30 {
        if step == "done" {
            break;
        }
        let input = run("candidate", &[]);
        let verdict = if input.contains('A') && input.contains('B') {
            "fail"
        } else {
            "pass"
        };
        step = run("verdict", &[&step, verdict]);
    }
    assert_eq!(step, "done");
    assert_eq!(run("best", &[]), "A\r\nB");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn global_plugins_share_state_but_project_overrides_are_independent() {
    let root = std::env::temp_dir().join(format!("kaos-plugin-layers-{}", std::process::id()));
    let a = Registry::layered(root.join("a"), root.join("global"));
    let b = Registry::layered(root.join("b"), root.join("global"));
    let g = a.global_view().unwrap();
    let name = "shift-report";
    let src = include_str!("../../examples/plugins/shift-report.scm");
    g.install(src).unwrap();
    g.set_setting(name, "team", "Worldwide").unwrap();
    assert_eq!(a.scope(name), "global");
    assert_eq!(b.settings(name).unwrap()["team"], "Worldwide");
    for reg in [&a, &b] {
        assert!(reg.set_setting(name, "team", "wrong").is_err());
        assert!(reg.set_enabled(name, false).is_err());
        assert!(reg.update(src).is_err());
        assert!(reg.remove(name).is_err());
        reg.load(name)
            .unwrap()
            .invoke_text("on-complete", &["task".into()], false)
            .unwrap();
    }
    assert_eq!(a.tick().unwrap().len(), 1);
    assert!(b.tick().unwrap().is_empty());
    let action = g.actions(name).unwrap().pop().unwrap();
    assert_eq!(action.payload, "Worldwide completed 2 jobs. Last job: task");
    assert!(a.decide(name, &action.id, true).is_err());
    g.decide(name, &action.id, false).unwrap();
    a.install(src).unwrap();
    assert_eq!(a.scope(name), "project");
    assert_eq!(
        a.entries()
            .unwrap()
            .iter()
            .filter(|(id, ..)| id == name)
            .count(),
        1
    );
    assert!(a.collision_warning(name).unwrap().contains("project copy"));
    assert!(g.collision_warning(name).is_some());
    assert!(b.collision_warning(name).is_none());
    assert!(a.actions(name).unwrap().is_empty());
    a.set_setting(name, "team", "Project A").unwrap();
    assert_eq!(b.settings(name).unwrap()["team"], "Worldwide");
    a.set_enabled(name, false).unwrap();
    assert!(a.load(name).is_err());
    assert!(a.collision_warning(name).unwrap().contains("disabled"));
    assert!(b.load(name).is_ok());
    a.set_enabled(name, true).unwrap();
    fs::write(a.path().join(name).join("manifest.rebis"), "(broken").unwrap();
    assert!(a.collision_warning(name).unwrap().contains("invalid"));
    assert!(a.load(name).is_err());
    assert!(b.load(name).is_ok());
    a.remove(name).unwrap();
    assert_eq!(a.scope(name), "global");
    assert!(a.collision_warning(name).is_none());
    assert_eq!(a.actions(name).unwrap()[0].status, "rejected");
    g.set_enabled(name, false).unwrap();
    assert!(a.load(name).is_err() && b.load(name).is_err());
    g.remove(name).unwrap();
    assert!(a.source(name).is_err() && b.source(name).is_err());
    fs::remove_dir_all(root).unwrap();
}
