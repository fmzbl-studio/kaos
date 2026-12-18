//! The shell's cast, as the window's background cast calls it.

/// Founding the first Archon of an empty Aeon is cast with no God to cast
/// as — the window passed `--god ""` for it, and an empty selector read as a
/// God called "" refused every such cast with "has no Gods yet".
#[test]
fn a_cast_with_no_god_founds_into_an_empty_aeon() {
    let scratch = std::env::temp_dir().join(format!("kaos-cast-command-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    std::env::set_var("KAOS_PLEROMA", scratch.join("pleroma"));
    std::env::set_var("KAOS_SESSION_DIR", scratch.join("sessions"));
    std::env::set_var("KAOS_PROCESSES_DIR", scratch.join("processes"));
    let mystery = scratch.join("found.rebis");
    std::fs::write(&mystery, "(enthrone \"Trading\" \"Run a trading desk.\")").unwrap();
    let args: Vec<String> = [
        "cast",
        mystery.to_str().unwrap(),
        "--yes",
        "--mv",
        "primordial",
        "--in",
        "origin",
        "--god",
        "",
    ]
    .iter()
    .map(|arg| (*arg).to_string())
    .collect();
    let said = kaos_universe::command::run(&args, kaos_universe::command::Ink::plain())
        .expect("an empty --god names no God, and the cast goes ahead");
    assert!(said.contains("Trading"), "{said}");
    let _ = std::fs::remove_dir_all(&scratch);
}
