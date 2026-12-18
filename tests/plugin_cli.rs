use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn isolated_plugin_workflow() {
    let root = std::env::temp_dir().join(format!("kaos-plugin-cli-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let command = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_kaos"));
        c.current_dir(&root)
            .env("KAOS_PLEROMA", &root)
            .env("KAOS_SESSION_DIR", root.join("sessions"))
            .arg("plugin");
        c
    };
    let run = |args: &[&str]| {
        let out = command().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    run(&["new", "echo"]);
    run(&["check", "echo.scm"]);
    run(&["install", "echo.scm"]);
    assert_eq!(run(&["run", "echo", "run", "(+ 1 2)"]), "(+ 1 2)\n");
    assert_eq!(
        run(&["emit", "on-build", "kaos", "passed"]),
        "kaos build passed\n"
    );
    let mut child = command()
        .args(["pipe", "log-alerts", "run"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"ok\nERROR disk full\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"Investigate: disk full\n");
    run(&["disable", "log-alerts"]);
    assert_eq!(run(&["emit", "on-build", "kaos", "passed"]), "");
    run(&["enable", "log-alerts"]);
    run(&["remove", "log-alerts"]);
    run(&["remove", "echo"]);
    assert!(!run(&["list"]).contains("log-alerts"));
    run(&["restore-defaults"]);
    assert!(run(&["list"]).contains("log-alerts"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn invoice_review_survives_restarts_and_preserves_data_on_update() {
    let root = std::env::temp_dir().join(format!("kaos-invoice-cli-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let run = |args: &[&str], ok: bool| {
        let output = Command::new(env!("CARGO_BIN_EXE_kaos"))
            .current_dir(&root)
            .env("KAOS_PLEROMA", &root)
            .env("KAOS_SESSION_DIR", root.join("sessions"))
            .env_remove("KAOS_CONNECTOR_ACCOUNTING")
            .arg("plugin")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            ok,
            "{args:?} {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/plugins/invoice-review.scm"
    );
    let name = "invoice-review";
    run(&["install", file], true);
    let id = run(&["run", name, "submit", "R-5", "1200"], true);
    assert_eq!(run(&["emit", "lookup", "R-5"], true), id);
    run(&["update", file], true);
    assert_eq!(run(&["run", name, "lookup", "R-5"], true), id);
    assert!(run(&["actions", name], true).contains("\"status\":\"pending\""));
    run(&["approve", name, id.trim()], true);
    run(&["reject", name, id.trim()], false);
    run(&["deliver", name, id.trim(), "accounting"], false);
    assert!(run(&["actions", name], true).contains("\"status\":\"approved\""));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn project_precedence_and_warnings_do_not_pollute_stdout() {
    let tmp = std::env::temp_dir().join(format!("kaos-scope-cli-{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    for (file, text) in [("common", "global"), ("override", "local")] {
        fs::write(
            tmp.join(file),
            format!(r#"(plugin "labels" (hook run () "{text}"))"#),
        )
        .unwrap();
    }
    let plugin = |project: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_kaos"))
            .current_dir(&tmp)
            .env("KAOS_SESSION_DIR", tmp.join("sessions"))
            .env("KAOS_PLEROMA", tmp.join(project))
            .arg("plugin")
            .args(args)
            .output()
            .unwrap()
    };
    assert!(plugin("alpha", &["--global", "install", "common"])
        .status
        .success());
    assert_eq!(
        plugin("beta", &["run", "labels", "run"]).stdout,
        b"global\n"
    );
    let installed = plugin("alpha", &["install", "override"]);
    assert!(installed.status.success());
    assert!(String::from_utf8_lossy(&installed.stderr).contains("Warning"));
    let local = plugin("alpha", &["run", "labels", "run"]);
    assert_eq!(local.stdout, b"local\n");
    assert!(String::from_utf8_lossy(&local.stderr).contains("project copy"));
    assert_eq!(
        plugin("alpha", &["--global", "run", "labels", "run"]).stdout,
        b"global\n"
    );
    assert!(plugin("alpha", &["disable", "labels"]).status.success());
    assert!(!plugin("alpha", &["run", "labels", "run"]).status.success());
    assert_eq!(
        plugin("beta", &["run", "labels", "run"]).stdout,
        b"global\n"
    );
    assert!(plugin("alpha", &["remove", "labels"]).status.success());
    assert_eq!(
        plugin("alpha", &["run", "labels", "run"]).stdout,
        b"global\n"
    );
    fs::remove_dir_all(tmp).unwrap();
}
