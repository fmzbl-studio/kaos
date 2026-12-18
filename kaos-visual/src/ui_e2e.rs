//! Input-driven tests of the same frame the native window draws.
use super::*;

struct Ui {
    ctx: egui::Context,
    editor: Editor,
    size: Vec2,
    labels: Vec<(String, Rect)>,
    time: f64,
    /// What the last frame put on the clipboard.
    copied: String,
    /// What the frames asked of the window, since the last look.
    commands: Vec<egui::ViewportCommand>,
}

impl Ui {
    fn new() -> Self {
        // The window reads and writes conversations: a scratch store, never
        // the person's own.
        crate::tests::scratch_session_store();
        let mut editor = Editor::new(Mandala::from_rebis("(-> \"draft\" \"review\")").unwrap());
        // No restored jobs: these tests only run their own deterministic work.
        editor.runs = runs::Desk::default();
        // The app's own fonts and theme, as the window installs them.
        let ctx = crate::test_context();
        install_theme(&ctx, editor.ink);
        let mut ui = Self {
            ctx,
            editor,
            size: egui::vec2(2400.0, 1100.0),
            labels: Vec::new(),
            time: 0.0,
            copied: String::new(),
            commands: Vec::new(),
        };
        ui.settle();
        ui
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let modifiers = events
            .iter()
            .rev()
            .find_map(|event| match event {
                egui::Event::Key { modifiers, .. }
                | egui::Event::PointerButton { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        let output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| self.editor.frame(ctx),
        );
        for viewport in output.viewport_output.values() {
            self.commands.extend(viewport.commands.iter().cloned());
        }
        if !output.platform_output.copied_text.is_empty() {
            self.copied = output.platform_output.copied_text.clone();
        }
        self.labels.clear();
        fn collect(shape: &egui::epaint::Shape, clip: Rect, labels: &mut Vec<(String, Rect)>) {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    let rect = Rect::from_min_size(text.pos, text.galley.size()).intersect(clip);
                    if rect.is_positive() {
                        assert!(rect.is_finite(), "non-finite text geometry");
                        labels.push((text.galley.text().into(), rect));
                    }
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, clip, labels);
                    }
                }
                _ => {}
            }
        }
        for shape in output.shapes {
            collect(&shape.shape, shape.clip_rect, &mut self.labels);
        }
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(Vec::new());
        }
    }

    fn click(&mut self, label: &str) {
        self.settle();
        // A control below the fold of a scrolling panel is scrolled to, as a
        // person would: the wheel over the middle of the window, a few turns.
        for _ in 0..12 {
            if self.labels.iter().any(|(text, _)| text == label) {
                break;
            }
            let middle = Pos2::new(self.size.x * 0.5, self.size.y * 0.5);
            self.frame(vec![
                egui::Event::PointerMoved(middle),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -120.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            self.settle();
        }
        let pos = self
            .labels
            .iter()
            .rev()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("missing visible control {label:?}: {:?}", self.labels))
            .1
            .center();
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        self.settle();
    }

    /// A right-click at `pos`, as a mouse does it.
    fn right_click(&mut self, pos: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        self.settle();
    }

    /// Which widget has the keyboard.
    fn editor_focus(&self) -> Option<egui::Id> {
        self.ctx.memory(|m| m.focused())
    }

    /// Where a label is drawn, if it is.
    fn find(&self, label: &str) -> Option<Pos2> {
        self.labels
            .iter()
            .rev()
            .find(|(text, _)| text == label)
            .map(|(_, rect)| rect.center())
    }

    fn text(&self) -> String {
        self.labels
            .iter()
            .map(|(text, _)| text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[test]
fn ui_e2e_every_tab_opens_from_its_visible_button_and_resizes() {
    // The rail's places, by the names it shows; the experimental ones are
    // folded under STUDIO and opened first.
    let mut cases = vec![
        (None, "Home", "home"),
        (None, "Chat", "chat"),
        (None, "Source", "source"),
        (None, "Mandala", "mandala"),
        (None, "Sigils", "sigils"),
        (None, "Multiverse", "multiverse"),
        (None, "Runs", "runs"),
        (None, "Actions", "actions"),
        (None, "Processes", "processes"),
        (None, "Plugins", "plugins"),
        (None, "Settings", "settings"),
        (Some("STUDIO"), "Drawn sigils", "drawn"),
        (Some("STUDIO"), "Generation", "generation"),
        (Some("STUDIO"), "Sound", "sound"),
    ];
    if cfg!(feature = "browser") {
        cases.push((Some("STUDIO"), "Web", "web"));
    }
    for (group, button, title) in cases {
        let mut ui = Ui::new();
        if let Some(group) = group {
            ui.click(group);
        }
        ui.click(button);
        let active = ui.editor.tabs.active_id().unwrap();
        let tab = ui.editor.tabs.iter().find(|tab| tab.id == active).unwrap();
        assert!(tab.title.contains(title), "{button} opened {}", tab.title);
        for size in [
            egui::vec2(1280.0, 800.0),
            egui::vec2(800.0, 600.0),
            egui::vec2(360.0, 640.0),
        ] {
            ui.size = size;
            ui.settle();
            assert!(!ui.labels.is_empty(), "{button} drew no text at {size:?}");
            assert_eq!(ui.editor.tabs.active_id(), Some(active));
        }
    }
}

#[test]
fn ui_e2e_run_options_respond_to_clicks_and_cancel_without_starting() {
    let mut ui = Ui::new();
    ui.editor.request_run_options(
        "\"draft\"".into(),
        None,
        std::collections::HashSet::new(),
        runs::Scope::Program,
        None,
    );
    ui.settle();
    assert!(ui.text().contains("FILE ACCESS"));
    for (label, expected) in [
        (
            "anywhere — whatever you can read",
            kaos_core::run_model::Access::Anywhere,
        ),
        (
            "extended — also what KAOS_LOAD_ROOTS names",
            kaos_core::run_model::Access::Extended,
        ),
        (
            "confined — this directory only",
            kaos_core::run_model::Access::Confined,
        ),
    ] {
        ui.click(label);
        assert_eq!(ui.editor.pending_run.as_ref().unwrap().access, expected);
    }
    ui.click("parallel");
    assert_eq!(
        ui.editor.pending_run.as_ref().unwrap().lane,
        runs::Lane::Parallel
    );
    ui.click("background");
    assert!(ui.editor.pending_run.as_ref().unwrap().detached);
    ui.click("full auto — retries failed work");
    assert!(ui.editor.pending_run.as_ref().unwrap().auto);
    ui.size = egui::vec2(800.0, 600.0);
    ui.settle();
    ui.click("cancel");
    assert!(ui.editor.pending_run.is_none());
    // Cancel started nothing. Other tests' detached runs, adopted from the
    // shared process registry, may be on the desk; this program's is not.
    assert!(
        !ui.editor
            .runs
            .runs
            .iter()
            .any(|run| run.source == "\"draft\""),
        "cancel started the run"
    );
}

#[test]
fn ui_e2e_settings_search_uses_keyboard_input() {
    let mut ui = Ui::new();
    ui.click("Settings");
    ui.click("model, timeout, Ollama, Rebis…");
    ui.frame(vec![egui::Event::Text("KAOS_CHAOS_EXPERT".into())]);
    ui.settle();
    assert!(ui.text().contains("KAOS_CHAOS_EXPERT"), "{}", ui.text());
    assert!(
        ui.text().contains("matching configuration entr"),
        "{}",
        ui.text()
    );
    assert!(
        matches!(ui.editor.tabs.active(), Some(Pane::Settings(pane)) if pane.search == "KAOS_CHAOS_EXPERT")
    );
}

#[test]
fn ui_e2e_tabs_can_be_created_cycled_and_closed_with_shortcuts() {
    let mut ui = Ui::new();
    let first = ui.editor.tabs.active_id();
    fn key(ui: &mut Ui, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            ui.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        ui.settle();
    }
    key(&mut ui, egui::Key::T, egui::Modifiers::CTRL);
    assert_eq!(ui.editor.tabs.len(), 2);
    assert_ne!(ui.editor.tabs.active_id(), first);
    let fresh = ui.editor.tabs.active_id();
    key(&mut ui, egui::Key::Tab, egui::Modifiers::CTRL);
    assert_eq!(ui.editor.tabs.active_id(), first);
    // Closing the first tab would ask first — it holds unsaved work — so the
    // shortcut closes the empty one it just opened.
    key(&mut ui, egui::Key::Tab, egui::Modifiers::CTRL);
    assert_eq!(ui.editor.tabs.active_id(), fresh);
    key(&mut ui, egui::Key::W, egui::Modifiers::CTRL);
    assert_eq!(ui.editor.tabs.len(), 1);
    assert_eq!(ui.editor.tabs.active_id(), first);
}

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("kaos-native-ui-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_source(ui: &mut Ui, path: &std::path::Path) {
    ui.click("Source");
    ui.click("program.rebis");
    ui.frame(vec![egui::Event::Text(path.display().to_string())]);
    ui.click("Open");
}

#[test]
fn ui_e2e_source_open_format_save_and_projection_export() {
    let scratch = Scratch::new();
    let path = scratch.0.join("source.rebis");
    let source = "(->  \"café 東京\"   \"review\")";
    std::fs::write(&path, source).unwrap();
    let mut ui = Ui::new();
    open_source(&mut ui, &path);
    assert!(
        matches!(ui.editor.tabs.active(), Some(Pane::Source(pane)) if pane.editor.source() == source)
    );
    ui.click("Format");
    ui.click("Save");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_ne!(saved, source, "format did not change the file");
    assert!(saved.contains("café 東京") && saved.contains("review"));
    let parsed = rebis_lang::parse(&saved).unwrap();
    ui.click("projection.txt");
    let export = scratch.0.join("tree.txt");
    ui.frame(vec![egui::Event::Text(export.display().to_string())]);
    ui.click("tree");
    ui.click("write projection");
    assert_eq!(
        std::fs::read_to_string(export).unwrap(),
        rebis_lang::tree(&parsed)
    );
    ui.click("terminal mandala");
    assert!(
        matches!(ui.editor.tabs.active(), Some(Pane::Source(pane)) if pane.projection == SourceProjection::Mandala)
    );
}

#[test]
#[ignore = "requires KAOS_BIN pointing to the built Kaos executable"]
fn ui_e2e_dry_run_executes_the_real_binary_and_renders_completion() {
    let binary = std::env::var_os("KAOS_BIN").expect("set KAOS_BIN to the built executable");
    assert!(std::path::Path::new(&binary).is_file());
    let scratch = Scratch::new();
    let path = scratch.0.join("run.rebis");
    // Dry prompts return `nothing`; the numeric plane returns an actual
    // deterministic answer so completion is meaningful without a provider.
    std::fs::write(&path, "(\"ui first\" \"ui second\" |([calls] <>)|)").unwrap();
    let mut ui = Ui::new();
    open_source(&mut ui, &path);
    ui.click("Run");
    ui.click("dry — deterministic, no model or tools");
    // The dialog's own button: the toolbar's is "Run", the dialog's "run".
    ui.click("run");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    // The editor may have adopted a live universe host. Only this fixture's
    // run belongs to the test and should finish before the deadline.
    let fixture = |run: &runs::Run| {
        run.source_path.as_ref() == Some(&path)
            || (run.source.contains("ui first") && run.source.contains("ui second"))
    };
    while !ui
        .editor
        .runs
        .runs
        .iter()
        .any(|run| fixture(run) && run.state.terminal())
        && std::time::Instant::now() < deadline
    {
        ui.frame(Vec::new());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ui.settle();
    let mut matching = ui.editor.runs.runs.iter().filter(|run| fixture(run));
    let run = matching
        .next()
        .unwrap_or_else(|| panic!("fixture missing: {}", ui.text()));
    assert!(matching.next().is_none(), "duplicate dry run");
    assert_eq!(run.mode, runs::Mode::Dry);
    assert_eq!(
        run.state,
        runs::State::Complete,
        "{:?}",
        run.output.as_slice()
    );
    let output = run.output.as_slice().join("\n");
    assert!(
        output.contains("ui first") && output.contains("ui second"),
        "{output}"
    );
    assert!(output.contains("result   2"), "{output}");
    assert!(
        ui.text().to_ascii_lowercase().contains("complete"),
        "{}",
        ui.text()
    );
}

/// Every tab that can be torn off keeps answering once it is: the torn
/// window's frames and the main window's, interleaved as the two windows
/// paint, each well under the time a desktop waits before offering to kill
/// the app. A frame that never returns trips the watchdog with the tab's name.
#[test]
fn ui_e2e_a_torn_off_tab_keeps_answering() {
    let cases = [
        (None, "Chat"),
        (None, "Source"),
        (None, "Mandala"),
        (None, "Sigils"),
        (None, "System"),
        (None, "Runs"),
        (None, "Actions"),
        (None, "Processes"),
        (None, "Settings"),
        (Some("STUDIO"), "Drawn sigils"),
        (Some("STUDIO"), "Generation"),
        (Some("STUDIO"), "Sound"),
    ];
    let mut report = Vec::new();
    for (group, button) in cases {
        let (done, finished) = std::sync::mpsc::channel::<()>();
        let name = button.to_string();
        let watchdog = std::thread::spawn(move || {
            if finished
                .recv_timeout(std::time::Duration::from_secs(90))
                .is_err()
            {
                eprintln!("the torn {name} tab never answered");
                std::process::abort();
            }
        });
        let mut ui = Ui::new();
        if let Some(group) = group {
            ui.click(group);
        }
        ui.click(button);
        let active = ui.editor.tabs.active_id().unwrap();
        if !ui.editor.tabs.get(active).is_some_and(can_tear) {
            let _ = done.send(());
            let _ = watchdog.join();
            continue;
        }
        let began = std::time::Instant::now();
        ui.editor.tear_off(active);
        let tore = began.elapsed();
        let torn_ctx = crate::test_context();
        install_theme(&torn_ctx, ui.editor.ink);
        let mut worst = tore;
        for frame in 0..40 {
            let began = std::time::Instant::now();
            ui.frame(Vec::new());
            let ink = ui.editor.ink;
            let window = ui.editor.torn.first().expect("the tab was torn off");
            window.with_editor(|editor| {
                let _ = torn_ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(720.0, 560.0),
                        )),
                        time: Some(frame as f64 / 60.0),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| editor.show_detached(ui, ink));
                    },
                );
            });
            worst = worst.max(began.elapsed());
        }
        let _ = done.send(());
        let _ = watchdog.join();
        report.push(format!(
            "{button}: tear {tore:?}, worst frame pair {worst:?}"
        ));
        assert!(
            worst < std::time::Duration::from_secs(2),
            "the torn {button} tab stalled: {}",
            report.join("; ")
        );
    }
    eprintln!("{}", report.join("\n"));
}

/// A right-click anywhere answers: on empty space the window's own menu,
/// whose submenus work; on a message, that message's verbs first, and the
/// clipboard gets the message; Escape closes it.
#[test]
fn ui_e2e_a_right_click_anywhere_opens_a_menu() {
    let mut ui = Ui::new();
    // Anywhere with nothing of its own: the window's menu.
    ui.click("Home");
    let empty = Pos2::new(ui.size.x * 0.6, ui.size.y * 0.85);
    assert!(ui.find("Go to").is_none(), "no menu before the click");
    ui.right_click(empty);
    assert!(
        ui.find("New chat").is_some(),
        "the app menu opened: {}",
        ui.text()
    );
    assert!(ui.find("Go to").is_some());
    // A submenu is reached through the menu, not dismissed by it: its
    // places are drawn beside the rail's own.
    let processes = |ui: &Ui| ui.labels.iter().filter(|(t, _)| t == "Processes").count();
    let before = processes(&ui);
    let go_to = ui.find("Go to").unwrap();
    for pressed in [true, false] {
        ui.frame(vec![
            egui::Event::PointerMoved(go_to),
            egui::Event::PointerButton {
                pos: go_to,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    ui.settle();
    assert!(
        processes(&ui) > before,
        "Go to opened its submenu: {}",
        ui.text()
    );
    // The submenu's own "Runs": the one drawn nearest the menu, right of it.
    let runs = ui
        .labels
        .iter()
        .filter(|(t, _)| t == "Runs")
        .map(|(_, rect)| rect.center())
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    assert!(
        (runs.x - go_to.x).abs() < 200.0,
        "the submenu's entry, beside the menu, not the rail's: {runs:?} vs {go_to:?}"
    );
    for pressed in [true, false] {
        ui.frame(vec![
            egui::Event::PointerMoved(runs),
            egui::Event::PointerButton {
                pos: runs,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    ui.settle();
    let active = ui.editor.tabs.active_id().unwrap();
    let tab = ui.editor.tabs.iter().find(|tab| tab.id == active).unwrap();
    assert!(
        tab.title.contains("runs"),
        "Go to › Runs opened {}",
        tab.title
    );
    assert!(ui.find("New chat").is_none(), "and the menu closed");

    // On a message: its own verbs come first.
    let mut chat = ChatPane {
        browsing: false,
        ..Default::default()
    };
    chat.session.push(
        kaos_core::sessions::Role::User,
        "what is the capital of Uruguay",
    );
    chat.session.push(
        kaos_core::sessions::Role::Model,
        "Montevideo is the capital.",
    );
    let id = ui.editor.tabs.open("chat", Pane::Chat(chat));
    ui.editor.tabs.select(id);
    ui.settle();
    let message = ui
        .labels
        .iter()
        .find(|(text, _)| text.contains("Montevideo"))
        .map(|(_, rect)| rect.center())
        .expect("the answer is on screen");
    ui.right_click(message);
    assert!(
        ui.find("Copy message").is_some(),
        "the message's verbs: {}",
        ui.text()
    );
    ui.click("Copy message");
    assert_eq!(ui.copied, "Montevideo is the capital.");

    // Escape closes it.
    ui.right_click(empty);
    assert!(ui.find("New chat").is_some());
    ui.frame(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    ui.settle();
    assert!(ui.find("New chat").is_none(), "Escape closed it");
}

/// A right-click on a text field offers to cut, copy and paste in it, and
/// choosing Paste asks the platform to paste there — the path the keys take.
#[test]
fn ui_e2e_a_text_field_can_be_pasted_into_from_its_menu() {
    let mut ui = Ui::new();
    ui.editor.chaos = false; // This assertion targets the ordinary-chat hint.
    ui.click("Chat");
    let field = ui.find("Ask Kaos anything").expect("the composer");
    for pressed in [true, false] {
        ui.frame(vec![
            egui::Event::PointerMoved(field),
            egui::Event::PointerButton {
                pos: field,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    ui.settle();
    assert!(
        ui.editor_focus().is_some(),
        "the composer took the keyboard"
    );
    ui.right_click(field);
    for edit in ["Cut", "Copy", "Paste"] {
        assert!(ui.find(edit).is_some(), "{edit} is offered: {}", ui.text());
    }
    ui.commands.clear();
    ui.click("Paste");
    assert!(
        ui.commands.contains(&egui::ViewportCommand::RequestPaste),
        "Paste asked the platform to paste: {:?}",
        ui.commands
    );
}

#[test]
fn ui_e2e_conversation_settings_collapse_restores_composer_height() {
    for size in [egui::vec2(1280.0, 820.0), egui::vec2(900.0, 620.0)] {
        for browsing in [true, false] {
            let mut ui = Ui::new();
            ui.size = size;
            ui.click("Chat");
            let draft = "A draft that must survive\nopening and closing settings";
            if let Some(Pane::Chat(chat)) = ui.editor.tabs.active_mut() {
                chat.browsing = browsing;
                chat.input = draft.into();
            }
            for _ in 0..30 {
                ui.frame(Vec::new());
            }
            let collapsed_top = ui.find("Conversation settings").unwrap().y;
            let send_y = ui.find("Send").unwrap().y;
            for _ in 0..2 {
                ui.click("Conversation settings");
                for _ in 0..30 {
                    ui.frame(Vec::new());
                }
                assert!(ui.find("Build mode").is_some(), "settings opened");
                assert!(ui.find("Conversation settings").unwrap().y < collapsed_top - 40.0);
                ui.click("Conversation settings");
                for _ in 0..30 {
                    ui.frame(Vec::new());
                }
                assert!(ui.find("Build mode").is_none(), "settings closed");
                let closed_top = ui.find("Conversation settings").unwrap().y;
                assert!(
                    (closed_top - collapsed_top).abs() < 1.0,
                    "closing settings must shrink the composer at {size:?}, browsing={browsing}: before {collapsed_top}, after {closed_top}"
                );
                assert!((ui.find("Send").unwrap().y - send_y).abs() < 1.0);
                assert!(
                    matches!(ui.editor.tabs.active(), Some(Pane::Chat(chat)) if chat.input == draft)
                );
            }
        }
    }
}

// These tests write credentials and live inference markers. Run each in its
// own process, with scratch HOME/config/process stores, so parallel UI tests
// and the developer's actual settings are unaffected.
fn settings_case_in_child(name: &str) -> bool {
    const MARKER: &str = "KAOS_TEST_SETTINGS_CASE";
    if std::env::var(MARKER).as_deref() == Ok(name) {
        return false;
    }
    let scratch = Scratch::new();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("ui_e2e::{name}"),
            "--nocapture",
            "--test-threads=1",
        ])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &scratch.0)
        .env("XDG_CONFIG_HOME", scratch.0.join("config"))
        .env("KAOS_HOME", scratch.0.join(".kaos"))
        .env("KAOS_PROCESSES_DIR", scratch.0.join("processes"))
        .env(MARKER, name)
        .status()
        .unwrap();
    assert!(status.success(), "isolated settings case failed: {name}");
    true
}

#[test]
fn ui_e2e_settings_save_keys_and_models() {
    if settings_case_in_child("ui_e2e_settings_save_keys_and_models") {
        return;
    }
    assert!(initialize_settings().is_none());
    kaos_core::config::set_value("KAOS_MODEL", "sim").unwrap();
    let mut ui = Ui::new();
    ui.click("Settings");
    ui.size = egui::vec2(900.0, 620.0);
    ui.settle();
    ui.click("model, timeout, Ollama, Rebis…");
    ui.frame(vec![egui::Event::Text("OPENROUTER_API_KEY".into())]);
    ui.settle();
    assert!(
        ui.text().contains("matching configuration entr"),
        "{}",
        ui.text()
    );
    assert!(!ui.text().contains("environment only"));
    ui.click("Paste openrouter API key");
    ui.frame(vec![egui::Event::Paste("sk-or-ui-test-key".into())]);
    ui.settle();
    assert!(!ui.text().contains("sk-or-ui-test-key"));
    assert!(matches!(ui.editor.tabs.active(), Some(Pane::Settings(pane)) if pane.dirty() == 1));
    ui.click("Save changes");
    assert!(matches!(ui.editor.tabs.active(), Some(Pane::Settings(pane)) if pane.dirty() == 0));
    assert_eq!(
        std::env::var("OPENROUTER_API_KEY").as_deref(),
        Ok("sk-or-ui-test-key")
    );
    let config = kaos_core::config::path();
    let credentials = config.with_file_name("credentials");
    assert!(std::fs::read_to_string(&credentials)
        .unwrap()
        .contains("OPENROUTER_API_KEY=sk-or-ui-test-key"));
    assert!(!std::fs::read_to_string(&config)
        .unwrap()
        .contains("sk-or-ui-test-key"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&credentials)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    // The standalone window rehydrates saved keys before making requests.
    std::env::remove_var("OPENROUTER_API_KEY");
    assert!(initialize_settings().is_none());
    assert_eq!(
        std::env::var("OPENROUTER_API_KEY").as_deref(),
        Ok("sk-or-ui-test-key")
    );
    ui.click("Paste openrouter API key");
    ui.frame(vec![egui::Event::Paste("sk-or-replacement".into())]);
    ui.click("Save key");
    assert_eq!(
        std::env::var("OPENROUTER_API_KEY").as_deref(),
        Ok("sk-or-replacement")
    );
    assert!(!ui.text().contains("sk-or-replacement"));
    ui.click("Remove key");
    ui.click("confirm");
    assert!(std::env::var_os("OPENROUTER_API_KEY").is_none());
    assert!(!std::fs::read_to_string(&credentials)
        .unwrap()
        .contains("OPENROUTER_API_KEY"));

    // Searching a collapsed group exposes the editable row immediately.
    ui.click("clear");
    ui.click("model, timeout, Ollama, Rebis…");
    ui.frame(vec![egui::Event::Text("KAOS_SEARCH_RESULTS".into())]);
    ui.click("8");
    for pressed in [true, false] {
        ui.frame(vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        }]);
    }
    ui.frame(vec![egui::Event::Text("12".into())]);
    ui.click("Save changes");
    assert_eq!(
        kaos_core::config::setting("KAOS_SEARCH_RESULTS").as_deref(),
        Some("12")
    );
    ui.click("Reset");
    ui.click("Save changes");
    assert_eq!(
        kaos_core::config::setting("KAOS_SEARCH_RESULTS").as_deref(),
        Some("8")
    );

    ui.click("clear");
    ui.click("model, timeout, Ollama, Rebis…");
    ui.frame(vec![egui::Event::Text("provider and model binding".into())]);
    ui.click("sim");
    for pressed in [true, false] {
        ui.frame(vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        }]);
    }
    ui.frame(vec![egui::Event::Text("openrouter:test/model".into())]);
    ui.click("Save changes");
    assert_eq!(
        kaos_core::config::setting("KAOS_MODEL").as_deref(),
        Some("openrouter:test/model")
    );

    ui.click("clear");
    ui.click("model, timeout, Ollama, Rebis…");
    ui.frame(vec![egui::Event::Text("KAOS_VOICE_MUTE".into())]);
    assert!(!ui.editor.muted());
    ui.click("Enabled");
    ui.click("Save changes");
    assert!(
        ui.editor.muted(),
        "Settings must update the cached header/voice switch"
    );
}

#[test]
fn ui_e2e_settings_startup_validation_and_restore() {
    if settings_case_in_child("ui_e2e_settings_startup_validation_and_restore") {
        return;
    }
    let path = kaos_core::config::path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "KAOS_MODEL = sim\nKAOS_CHAT_TIMEOUT_S = 345\n").unwrap();
    std::fs::write(
        path.with_file_name("credentials"),
        "OPENROUTER_API_KEY=sk-startup-fixture\n",
    )
    .unwrap();
    std::env::set_var("KAOS_TIMEOUT_S", "777");
    assert!(initialize_settings().is_none());
    assert_eq!(
        kaos_core::config::setting("KAOS_MODEL").as_deref(),
        Some("sim")
    );
    assert_eq!(std::env::var("KAOS_CHAT_TIMEOUT_S").as_deref(), Ok("345"));
    assert_eq!(
        std::env::var("OPENROUTER_API_KEY").as_deref(),
        Ok("sk-startup-fixture")
    );

    let mut pane = settings::SettingsPane::load();
    pane.values.insert("KAOS_TIMEOUT_S".into(), "888".into());
    pane.values.insert(
        "OPENROUTER_BASE_URL".into(),
        "http://localhost:12345".into(),
    );
    pane.values.insert("KAOS_MAX_TOKENS".into(), "many".into());
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(pane.save().is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    pane.values.insert("KAOS_MAX_TOKENS".into(), "1234".into());
    pane.save().unwrap();
    assert_eq!(std::env::var("KAOS_TIMEOUT_S").as_deref(), Ok("777"));
    assert_eq!(
        kaos_core::config::value("KAOS_TIMEOUT_S").as_deref(),
        Some("888")
    );
    assert_eq!(
        std::env::var("OPENROUTER_BASE_URL").as_deref(),
        Ok("http://localhost:12345")
    );
    assert_eq!(std::env::var("KAOS_MAX_TOKENS").as_deref(), Ok("1234"));

    for key in [
        "KAOS_SEQUENTIAL",
        "KAOS_ALLOW_SUDO",
        "KAOS_FULL_MACHINE_ACCESS",
    ] {
        pane.values.insert(key.into(), "true".into());
    }
    pane.save().unwrap();
    assert!(kaos_agent::inference::multiverse_sudo_allowed());
    assert!(kaos_agent::inference::full_machine_access());
    pane.restore().unwrap();
    assert!(!kaos_agent::inference::multiverse_sudo_allowed());
    assert!(!kaos_agent::inference::full_machine_access());
    assert_eq!(std::env::var("KAOS_SEQUENTIAL").as_deref(), Ok("0"));
    assert_eq!(
        kaos_core::config::setting("OPENROUTER_BASE_URL"),
        kaos_core::config::default_value("OPENROUTER_BASE_URL")
    );
    assert_eq!(
        std::env::var("OPENROUTER_API_KEY").as_deref(),
        Ok("sk-startup-fixture")
    );
}

/// Opt-in measurements against the selected local stores. Never starts a
/// model, resumes a run, or reconciles background hosts.
#[test]
#[ignore = "profiles the selected local history; run explicitly with --nocapture"]
fn startup_history_profile() {
    let start = std::time::Instant::now();
    let mut desk = runs::Desk::default();
    desk.restore();
    eprintln!(
        "startup: restored {} runs in {:?}",
        desk.runs.len(),
        start.elapsed()
    );
    let start = std::time::Instant::now();
    let summaries = kaos_core::sessions::Store::default_store().list();
    eprintln!(
        "startup: read {} session summaries in {:?}",
        summaries.len(),
        start.elapsed()
    );
    let start = std::time::Instant::now();
    let hosts = kaos_universe::host::running();
    eprintln!(
        "startup: found {} live hosts in {:?}",
        hosts.len(),
        start.elapsed()
    );
    let start = std::time::Instant::now();
    let studio = multiverse::Studio::open();
    eprintln!("startup: opened Abraxas in {:?}", start.elapsed());
    drop(studio);
}

/// The btw button opens a parallel chat: a real conversation of its own,
/// docked beside the main one so both stay on screen, ready to type into,
/// and reading the main conversation as context without writing to it.
/// It used to open a blank tab on the session list, in place of the chat.
#[test]
fn ui_e2e_btw_opens_a_parallel_chat_beside_the_main_one() {
    let mut ui = Ui::new();
    let mut main = ChatPane {
        browsing: false,
        authority: Some(kaos_core::authority::Authority::default()),
        ..Default::default()
    };
    main.session.model = "sim".into();
    main.session.push(
        kaos_core::sessions::Role::User,
        "rename the flag to --strict",
    );
    main.session
        .push(kaos_core::sessions::Role::Model, "Renamed in three files.");
    let main_id = main.session.id.clone();
    let tab = ui.editor.tabs.open("chat", Pane::Chat(main));
    ui.editor.tabs.select(tab);
    ui.settle();
    let main_x = ui
        .find("Renamed in three files.")
        .expect("the main chat is on screen")
        .x;

    ui.click("btw");
    let side: Vec<&ChatPane> = ui
        .editor
        .tabs
        .iter()
        .filter_map(|tab| match &tab.content {
            Pane::Chat(chat) if chat.session.side_of.is_some() => Some(chat),
            _ => None,
        })
        .collect();
    assert_eq!(side.len(), 1, "one side chat opened");
    let btw = side[0];
    assert_eq!(
        btw.session.side_of.as_deref(),
        Some(main_id.as_str()),
        "beside the main chat"
    );
    assert!(!btw.browsing, "a composer, not the session list");
    assert_eq!(btw.session.model, "sim", "the main chat's model");
    assert!(
        btw.authority.is_some(),
        "the main chat's permission: no dialog before the first turn"
    );
    assert_ne!(btw.session.id, main_id, "its own conversation");
    let btw_session = btw.session.id.clone();

    // Both in view, side by side: the main chat still shows its answer, and
    // the btw's banner sits to its right.
    let banner = ui
        .labels
        .iter()
        .find(|(text, _)| text.starts_with("btw · a side chat"))
        .map(|(_, rect)| rect.center())
        .unwrap_or_else(|| panic!("the btw pane is on screen: {}", ui.text()));
    let still = ui.find("Renamed in three files.").unwrap_or_else(|| {
        panic!(
            "the main chat stays in view; tabs {:?}, labels:\n{}",
            ui.editor
                .tabs
                .iter()
                .map(|tab| tab.title.clone())
                .collect::<Vec<_>>(),
            ui.text()
        )
    });
    assert!(
        banner.x > still.x && (still.x - main_x).abs() < ui.size.x,
        "beside, not instead of"
    );

    // Its turn reads the main conversation; the main chat gains nothing.
    let (side_context, _) = ui
        .editor
        .main_conversation_of(&btw_session, 10)
        .expect("a btw reads its main chat");
    assert!(
        side_context.contains("rename the flag") && side_context.contains("Renamed in three files")
    );
    let main_turns = ui
        .editor
        .tabs
        .iter()
        .find_map(|tab| match &tab.content {
            Pane::Chat(chat) if chat.session.id == main_id => Some(chat.session.turns.len()),
            _ => None,
        })
        .unwrap();
    assert_eq!(main_turns, 2, "nothing written back to the main chat");

    // `/btw QUESTION` from the main composer opens another, beside it too.
    ui.editor.tabs.select(tab);
    if let Some(Pane::Chat(chat)) = ui.editor.tabs.active_mut() {
        chat.input = "/btw is --strict documented?".into();
    }
    ui.settle();
    // Two composers are on screen now; the main chat's is the left one.
    let send = ui
        .labels
        .iter()
        .filter(|(text, _)| text == "Send")
        .map(|(_, rect)| rect.center())
        .min_by(|a, b| a.x.total_cmp(&b.x))
        .expect("the main chat's Send");
    for pressed in [true, false] {
        ui.frame(vec![
            egui::Event::PointerMoved(send),
            egui::Event::PointerButton {
                pos: send,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    ui.settle();
    let sides = ui
        .editor
        .tabs
        .iter()
        .filter(|tab| matches!(&tab.content, Pane::Chat(chat) if chat.session.side_of.as_deref() == Some(main_id.as_str())))
        .count();
    assert_eq!(sides, 2, "a second side chat");
    let asked = ui.editor.tabs.iter().any(|tab| {
        matches!(&tab.content, Pane::Chat(chat) if chat.session.side_of.is_some()
            && chat.session.turns.first().is_some_and(|turn| turn.text == "is --strict documented?"))
    });
    assert!(
        asked,
        "its question went to the side chat, not the main one"
    );
}
