//! A program's own modules must resolve when the host runs its TEXT.
//!
//! `(# loki/tools)` means `loki/tools.rebis` beside the program, and
//! `kaos rebis run rebis/main.rebis` infers that directory from the file it was
//! handed. Two hosts cannot: the TUI runs the editor BUFFER, so the argument is
//! Rebis source with no directory at all, and the visual desk runs a snapshot it
//! wrote to the temp directory, so the directory it would infer holds nothing.
//!
//! Both then resolved the fetched `std/` collection and none of the program's
//! own modules — which surfaces as a list of undefined macros and a `%` gate
//! that "returned no value", never as a missing directory. `--program-root=` is
//! how a host that knows where the buffer came from says so.

use std::process::Command;

/// A program directory holding one module and one program that imports it.
fn scratch(name: &str) -> std::path::PathBuf {
    let root =
        std::env::temp_dir().join(format!("kaos-program-root-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("here")).expect("a scratch directory");
    std::fs::write(
        root.join("here/tools.rebis"),
        "(\n  (~ answer () '\"forty two\")\n)\n",
    )
    .expect("the module");
    root
}

fn run(args: &[&str], cwd: &std::path::Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_kaos"))
        .args(args)
        .current_dir(cwd)
        .env_remove("REBIS_COLLECTION_PATH")
        .output()
        .expect("kaos should run");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_stated_program_root_resolves_a_programs_own_modules() {
    let root = scratch("stated");
    let program = "((# here/tools) (answer))";

    // The failure this guards: run as TEXT, nothing says where the program
    // lives, and its own module cannot be found.
    let bare = run(&["rebis", "run", "--dry", program], &root);
    assert!(
        bare.contains("was not found") || bare.contains("undefined macro `answer`"),
        "a program run as text has no root to resolve against:\n{bare}"
    );

    // Stated, it resolves — exactly as it would had the file itself been named.
    let stated = run(
        &["rebis", "run", "--dry", "--program-root=.", program],
        &root,
    );
    assert!(
        stated.contains("module here/tools loaded"),
        "a stated root should resolve the program's own modules:\n{stated}"
    );
    assert!(
        !stated.contains("undefined macro"),
        "nothing should be left undefined:\n{stated}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_stated_root_wins_over_the_files_own_directory() {
    let root = scratch("snapshot");
    // The visual desk's shape: the source is copied somewhere else and THAT
    // path is handed over, so the directory the child would infer is wrong.
    let snapshot = std::env::temp_dir().join(format!(
        "kaos-program-root-snapshot-{}.rebis",
        std::process::id()
    ));
    std::fs::write(&snapshot, "((# here/tools) (answer))").expect("the snapshot");
    let snapshot_arg = snapshot.display().to_string();

    let inferred = run(&["rebis", "run", "--dry", &snapshot_arg], &root);
    assert!(
        inferred.contains("was not found") || inferred.contains("undefined macro `answer`"),
        "the snapshot's own directory holds no modules:\n{inferred}"
    );

    let stated = run(
        &[
            "rebis",
            "run",
            "--dry",
            &format!("--program-root={}", root.display()),
            &snapshot_arg,
        ],
        &root,
    );
    assert!(
        stated.contains("module here/tools loaded"),
        "the stated root should win over the snapshot's directory:\n{stated}"
    );

    let _ = std::fs::remove_file(&snapshot);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_program_root_that_is_not_a_directory_is_refused() {
    let root = scratch("refused");
    let output = Command::new(env!("CARGO_BIN_EXE_kaos"))
        .args([
            "rebis",
            "run",
            "--dry",
            "--program-root=nowhere-at-all",
            "\"a\"",
        ])
        .current_dir(&root)
        .output()
        .expect("kaos should run");
    assert_eq!(output.status.code(), Some(2), "a bad root is a usage error");
    assert!(String::from_utf8_lossy(&output.stderr).contains("is not a directory"));
    let _ = std::fs::remove_dir_all(&root);
}
