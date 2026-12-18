use super::*;

fn screen(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

fn palette(app: &mut App, command: &str) {
    app.on_key(KeyCode::Char('k'), KeyModifiers::CONTROL);
    for character in command.chars() {
        app.on_key(KeyCode::Char(character), KeyModifiers::NONE);
    }
    app.on_key(KeyCode::Enter, KeyModifiers::NONE);
}

#[test]
fn advertised_host_commands_leave_the_workspace_dispatcher() {
    let mut workspace = RebisWorkspace::open(PathBuf::from("."), None).unwrap();
    for command in [
        "processes",
        "processes pause example",
        "processes resume example",
        "processes input example answer hello world",
        "background on",
        "auto off",
        "depth adaptive",
        "attempts 3",
        "browser status",
        "genesis",
        "sessions",
        "resume example",
        "forget-session example",
    ] {
        workspace.command = command.into();
        assert!(
            matches!(workspace.execute_kaos_command(), WorkspaceAction::Kaos(actual) if actual == command),
            "advertised command /{command} never reached its host"
        );
    }
}

#[test]
fn keyboard_palette_changes_run_stances_and_shows_process_errors() {
    let mut app = App::new();
    app.open_rebis(None);
    app.rebis.as_mut().unwrap().dismiss_chaos_star();
    app.rebis
        .as_mut()
        .unwrap()
        .editor
        .replace("\"unsaved text\"".into());
    palette(&mut app, "background on");
    assert!(app.background_runs);
    palette(&mut app, "auto on");
    assert!(app.auto_mode);
    palette(&mut app, "auto off");
    assert!(!app.auto_mode);
    palette(&mut app, "depth unknown");
    assert!(screen(&mut app, 120, 30).contains("usage: /depth"));
    palette(&mut app, "attempts 0");
    assert!(screen(&mut app, 120, 30).contains("usage: /attempts N"));
    palette(&mut app, "processes pause ui-test-missing-id");
    assert!(app.rebis.is_none(), "the transcript must be visible");
    assert!(screen(&mut app, 120, 30).contains("no process called ui-test-missing-id"));
    app.dispatch("/rebis");
    assert_eq!(
        app.rebis.as_ref().unwrap().editor.source(),
        "\"unsaved text\""
    );
}

#[test]
fn process_controls_report_invalid_input_instead_of_listing() {
    let mut app = App::new();
    for (command, expected) in [
        ("/processes pause", "usage: /processes pause <id>"),
        ("/processes resume", "usage: /processes resume <id>"),
        (
            "/processes input missing port",
            "usage: /processes input <id> <port> <value>",
        ),
        (
            "/processes resuem missing",
            "unknown process command: resuem",
        ),
    ] {
        app.dispatch(command);
        assert!(screen(&mut app, 140, 30).contains(expected), "{command}");
    }
    for catalog in [MAIN_SLASH_COMMANDS, REBIS_SLASH_COMMANDS] {
        for verb in ["pause", "resume", "input", "stop", "log", "forget", "reap"] {
            assert!(catalog
                .iter()
                .any(|spec| spec.insert.trim() == format!("processes {verb}")));
        }
    }
}

#[test]
fn btw_is_advertised_and_guards_its_input() {
    let mut app = App::new();
    // An empty `/btw` explains itself instead of spawning anything.
    app.dispatch("/btw");
    assert!(screen(&mut app, 120, 30).contains("usage: /btw QUESTION"));
    // The command is advertised in both palettes.
    for catalog in [MAIN_SLASH_COMMANDS, REBIS_SLASH_COMMANDS] {
        assert!(catalog
            .iter()
            .any(|spec| spec.display.trim() == "btw [QUESTION]"));
    }
}

#[test]
fn terminal_surfaces_survive_small_sizes_and_resize() {
    let mut app = App::new();
    app.open_rebis(None);
    app.rebis.as_mut().unwrap().dismiss_chaos_star();
    for command in [
        "tree", "mandala", "sigils", "runs", "output", "help", "source",
    ] {
        palette(&mut app, command);
        for (width, height) in [(1, 1), (20, 5), (46, 14), (80, 24), (160, 48)] {
            let output = screen(&mut app, width, height);
            assert!(!output.is_empty(), "{command} at {width}x{height}");
        }
    }
}

#[test]
fn an_abraxas_question_is_offered_numbered_and_a_wrong_number_keeps_it() {
    let mut app = App::new();
    let choice = kaos_universe::abraxas::choice::of(
        "```choice\nWhere should this go?\n- Imaginary plane: quick, nothing kept\n- Multiverse: a being keeps it\n```",
    )
    .unwrap();
    app.offer_abraxas_choice(choice);
    let shown = screen(&mut app, 120, 40);
    for line in [
        "? Where should this go?",
        "1 Imaginary plane — quick, nothing kept",
        "2 Multiverse — a being keeps it",
        "type the number, or /pick N",
    ] {
        assert!(shown.contains(line), "{line:?} is on screen:\n{shown}");
    }
    app.pick_abraxas(3);
    assert!(
        app.abraxas_choice.is_some(),
        "a wrong number leaves the question asked"
    );
    app.pick_abraxas(0);
    assert!(app.abraxas_choice.is_some());
}
