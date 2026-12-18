//! The non-interactive surface must expose the stateful operations offered by
//! Visual and the TUI. These tests invoke the real binary: a helper existing in
//! Rust is not parity if command dispatch never reaches it.

use std::process::Command;

#[test]
fn piped_host_archive_preserves_roles_and_rejects_malformed_input() {
    use std::io::Write;
    use std::process::Stdio;

    let directory = scratch();
    let history = "older résumé 🐈\nORIGIN=output\nTEXT_BYTES=99";
    let prompt = "KAOS_RUN_CHAT_DATA\ncurrent question";
    let transport = format!(
        "KAOS_CONTEXT_DATA\nVERSION=1\nENTRIES=1\nORIGIN=chat-user\nTEXT_BYTES={}\n{history}\nPROMPT_BYTES={}\n{prompt}\n",
        history.len(), prompt.len()
    );
    for (input, expected) in [
        (transport.clone(), 0),
        (transport.replacen("TEXT_BYTES=", "TEXT_BYTES=x", 1), 2),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kaos"))
            .args([
                "rebis",
                "run",
                "--dry",
                "(= found ?< (origin chat-user) <\"résumé\">> |([context-count] found)|)",
            ])
            .current_dir(&directory)
            .env("HOME", &directory)
            .env("XDG_CONFIG_HOME", directory.join("config"))
            .env("KAOS_AUTO", "0")
            .env("KAOS_REBIS_RESTART", "0")
            .env("KAOS_REBIS_MAX_CALLS", "0")
            .env("KAOS_SESSION", "")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(expected), "{stdout}\n{stderr}");
        assert!(!stdout.contains("event    prompt started"), "{stdout}");
        if expected == 0 {
            assert!(
                stdout
                    .lines()
                    .any(|line| line.split_whitespace().collect::<Vec<_>>() == ["result", "1"]),
                "{stdout}"
            );
        } else {
            assert!(stderr.contains("invalid input context"), "{stderr}");
        }
    }
    let _ = std::fs::remove_dir_all(directory);
}

fn scratch() -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "kaos-cli-parity-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn kaos(home: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kaos"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("KAOS_SESSION_DIR", home.join("sessions"))
        .env("KAOS_PROCESSES_DIR", home.join("processes"))
        .output()
        .expect("kaos runs")
}

#[test]
fn context_selection_obeys_the_host_limit_in_a_cli_dry_run() {
    let directory = scratch();
    let program = directory.join("context.rebis");
    std::fs::write(&program, "?< (origin source) <\"needle\">> ; needle").unwrap();
    for (limit, expected_code) in [("8388608", 0), ("0", 3)] {
        let output = Command::new(env!("CARGO_BIN_EXE_kaos"))
            .args(["rebis", "run", "--dry"])
            .arg(&program)
            .env("XDG_CONFIG_HOME", directory.join("config"))
            .env("KAOS_SESSION_DIR", directory.join("sessions"))
            .env("KAOS_PROCESSES_DIR", directory.join("processes"))
            .env("KAOS_REBIS_MAX_CONTEXT_VISITS", limit)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            output.status.code(),
            Some(expected_code),
            "{text}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if expected_code == 0 {
            assert!(text.contains("[source #"), "{text}");
        } else {
            assert!(text.contains("context traversal limit"), "{text}");
        }
    }
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn frontend_state_is_reachable_from_bash() {
    let home = scratch();
    for args in [
        &["config", "path"][..],
        &["theme", "status"],
        &["chaos", "status"],
        &["sessions", "list"],
        &["sigils", "list"],
        &["web", "status"],
        &["processes", "help"],
    ] {
        if args[0] == "web" && !cfg!(feature = "browser") {
            continue;
        }
        let output = kaos(&home, args);
        assert!(
            output.status.success(),
            "kaos {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let help = String::from_utf8(kaos(&home, &["processes", "help"]).stdout).unwrap();
    assert!(help.contains("pause <id|all>"));
    assert!(help.contains("resume <id|all>"));
    assert!(help.contains("input <id> <port> <value>"));

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn universe_help_keeps_the_legacy_command_alias() {
    let home = scratch();
    let canonical = kaos(&home, &["pleroma", "help"]);
    let legacy = kaos(&home, &["universe", "help"]);

    assert!(canonical.status.success(), "canonical help failed");
    assert!(legacy.status.success(), "legacy help failed");
    assert_eq!(canonical.stdout, legacy.stdout);
    assert!(String::from_utf8_lossy(&legacy.stdout).contains("kaos pleroma"));

    let _ = std::fs::remove_dir_all(home);
}

/// The CLI answers for itself before it reaches a model.
///
/// Every leading word here is a task on purpose — `kaos fix the parser` works
/// with no subcommand — and that rule swallowed `kaos --version` too, casting
/// an unrecognised flag as though it were an intent. It opened a rite. On a
/// local 27B that is minutes of somebody watching a header, for a typo, and it
/// is a model call either way.
///
/// The guard is deliberately narrow: a leading `-`, nothing else. Prose does
/// not start with a hyphen, and anything that does is a flag somebody got
/// wrong rather than something they meant to say.
#[test]
fn the_cli_answers_for_itself_before_it_reaches_a_model() {
    let home = scratch();

    let version = kaos(&home, &["--version"]);
    assert!(
        version.status.success(),
        "kaos --version failed: {}",
        String::from_utf8_lossy(&version.stderr)
    );
    let text = String::from_utf8(version.stdout).unwrap();
    assert!(
        text.starts_with(&format!("kaos {}", env!("CARGO_PKG_VERSION"))),
        "{text}"
    );
    // Which surfaces this binary actually has. `kaos web` needs `browser` and
    // `kaos visual` needs `visual`, so two installs of one version can disagree
    // about what Kaos is; without this line that only shows up as a failure at
    // the moment somebody reaches for the missing one.
    assert!(text.contains("features:"), "{text}");
    assert_eq!(
        String::from_utf8(kaos(&home, &["-V"]).stdout).unwrap(),
        text,
        "the short form is the same answer"
    );

    // An unknown flag is refused, with the usage code the rest of this CLI
    // already exits with — and without a model call. A test that hung here
    // would be this bug coming back.
    let unknown = kaos(&home, &["--no-such-flag"]);
    assert_eq!(unknown.status.code(), Some(2), "an unknown flag was cast");
    let complaint = String::from_utf8_lossy(&unknown.stderr);
    assert!(complaint.contains("unknown flag"), "{complaint}");
    assert!(
        complaint.contains("kaos cast"),
        "and it says how to say it on purpose: {complaint}"
    );

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn telegram_entry_points_are_feature_gated_and_do_not_initialize_agents() {
    let home = scratch();
    {
        let help = kaos(&home, &["telegram", "help"]);
        if cfg!(feature = "telegram") {
            assert!(help.status.success());
            let text = String::from_utf8_lossy(&help.stdout);
            assert!(text.contains("kaos telegram visual"));
            assert!(text.contains("kaos telegram run"));
            assert!(!text.contains("kaos bot"));
        } else {
            assert_eq!(help.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&help.stderr).contains("--features telegram"));
        }
    }
    let removed = kaos(&home, &["bot"]);
    assert_eq!(removed.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&removed.stderr).contains("Use `kaos telegram`"));
    #[cfg(feature = "telegram")]
    {
        let path = kaos(&home, &["telegram", "path"]);
        assert!(path.status.success());
        assert!(String::from_utf8_lossy(&path.stdout).contains("telegram/config.json"));
        let screen = kaos(&home, &["telegram"]);
        assert!(!screen.status.success());
        assert!(String::from_utf8_lossy(&screen.stderr).contains("needs a terminal"));
    }
    assert!(
        !home.join("config/kaos/config").exists(),
        "bot startup must not create unrelated Kaos settings"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn offline_rebis_check_enforces_imported_types_and_resolution_errors() {
    let home = scratch();
    let entry = home.join("entry.rebis");
    let module = home.join("typed.rebis");
    std::fs::write(&module, "(_ typed 1 1) (~ typed (x) x)").unwrap();
    for (source, valid) in [
        ("(# typed) (typed (__ 1 (.)))", true),
        ("(# typed) (typed (__ $ \"wrong\"))", false),
        ("(# absent)", false),
        ("(__ 1", false),
        // Imported templates need their caller's guard, not a definition-site guard.
        ("(# std/control) (__ 1 (.))", true),
        ("(>< \"unprotected\")", false),
    ] {
        std::fs::write(&entry, source).unwrap();
        let output = kaos(&home, &["rebis", "check", entry.to_str().unwrap()]);
        assert_eq!(
            output.status.success(),
            valid,
            "{source}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!String::from_utf8_lossy(&output.stdout).contains("event    prompt started"));
    }
    std::fs::write(&entry, "(# typed)").unwrap();
    for broken in ["(~ typed (x) x", "(# typed)", "((~ typed (x) x) |1|)"] {
        std::fs::write(&module, broken).unwrap();
        let output = kaos(&home, &["rebis", "check", entry.to_str().unwrap()]);
        assert!(!output.status.success(), "{broken}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("rebis:"));
    }
    std::fs::remove_dir_all(home).unwrap();
}
