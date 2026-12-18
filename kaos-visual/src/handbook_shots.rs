//! Reproducible handbook images: real UI, fictional training data.
//! Never contacts a provider or reads a person's conversations.
use super::*;

#[test]
fn handbook_screenshots() {
    let Some(destination) = std::env::var_os("KAOS_HANDBOOK_SHOTS") else {
        return;
    };
    // Other UI tests change process-wide overrides. Render in our own process
    // so the handbook can never pick up a person's live runs or configuration.
    if std::env::var_os("KAOS_HANDBOOK_ISOLATED").is_none() {
        let scratch = std::env::temp_dir().join(format!("kaos-book-render-{}", std::process::id()));
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "handbook_shots::handbook_screenshots",
                "--nocapture",
            ])
            .env("KAOS_HANDBOOK_ISOLATED", "1")
            .env("KAOS_PROCESSES_DIR", scratch.join("processes"))
            .env("KAOS_SESSION_DIR", scratch.join("sessions"))
            .env("XDG_CONFIG_HOME", scratch.join("config"))
            .env("KAOS_MODEL", "ollama:example")
            .env("KAOS_COLLECTION_FETCH", "false")
            .env("KAOS_CHAOS", "false")
            .status()
            .unwrap();
        assert!(status.success(), "isolated handbook rendering failed");
        let _ = std::fs::remove_dir_all(scratch);
        return;
    }
    let destination = std::path::PathBuf::from(destination);
    std::fs::create_dir_all(&destination).unwrap();
    crate::tests::scratch_session_store();
    let store = std::env::temp_dir().join(format!("kaos-handbook-{}", std::process::id()));
    std::fs::create_dir_all(&store).unwrap();
    let root = kaos_universe::universe_dir_in(&store);
    use kaos_universe::attention::{post, InputRequest, Priority};
    let first = post(&root, "release", InputRequest { kind: "question", title: "Choose the release target",
        message: "The staging checks passed in this training example. Should the team prepare a release candidate or continue testing?",
        priority: Priority::High, reason: "The release target and timing are your decision." }, serde_json::json!({"source":"Abraxas","training":true})).unwrap();
    post(&root, "access", InputRequest { kind: "help", title: "Provide the sample data",
        message: "Please provide the anonymized sample or its approved location so the reviewer can reproduce the failure.",
        priority: Priority::Normal, reason: "The sample is held outside the workspace and only you can supply access." }, serde_json::Value::Null).unwrap();
    post(
        &root,
        "report",
        InputRequest {
            kind: "review",
            title: "Approve the release plan",
            message: "Review the evidence and confirm whether the proposed release may proceed.",
            priority: Priority::Low,
            reason: "Publishing requires your approval under the current instructions.",
        },
        serde_json::Value::Null,
    )
    .unwrap();
    let source = "([\"Compare both reports. Cite evidence and unresolved questions.\"]\n  (-> \"Inspect the requirements.\"\n      \"Write a short acceptance checklist.\")\n  (-> \"Inspect the proposed implementation.\"\n      \"Write a report of concrete risks.\"))";
    for view in [
        "home",
        "inbox",
        "source",
        "mandala",
        "chat",
        "settings",
        "multiverse",
        "runs",
    ] {
        let ctx = crate::test_context();
        let ink = Ink::in_mode(true);
        install_theme(&ctx, ink);
        install_fonts(&ctx);
        let mut editor = Editor::new(Mandala::from_rebis(source).unwrap());
        editor.ink = ink;
        editor.cwd = std::path::PathBuf::from("/workspace/training");
        editor.runs = runs::Desk::default();
        editor.runs.model = "sim".into();
        editor.abraxas = Some(Box::new(multiverse::Studio::open_in(store.clone())));
        match view {
            "home" => editor.open_home(),
            "inbox" => editor.open_inbox(Some(first.id.clone())),
            "mandala" => {}
            "source" => {
                editor.tabs.open(
                    "review.rebis",
                    Pane::Source(SourcePane {
                        editor: kaos_workspace::rebis_workspace::Editor::new(source),
                        ..Default::default()
                    }),
                );
            }
            "chat" => {
                let mut chat = ChatPane {
                    browsing: false,
                    ..Default::default()
                };
                chat.session.model = "sim".into();
                chat.session.push(kaos_core::sessions::Role::User, "Review this training change. Report the evidence, open questions and next step.");
                chat.session.push(kaos_core::sessions::Role::Model, "Training example: the patch and its tests are ready for review.\n\n- Evidence: attach the test command and its output.\n- Open question: which release target should we use?\n- Next step: answer the item in Abraxas Inbox, then review the proposed action.\n\nThis example is a fixture; no live model work was performed.");
                editor.tabs.open("Training conversation", Pane::Chat(chat));
            }
            "settings" => {
                editor.tabs.open(
                    "Settings",
                    Pane::Settings(settings::SettingsPane::default()),
                );
            }
            "multiverse" => {
                editor.tabs.open(
                    "Multiverse",
                    Pane::Multiverse(Box::new(multiverse::Studio::open_in(store.clone()))),
                );
            }
            "runs" => {
                editor.tabs.open("Runs", Pane::Runs);
            }
            _ => unreachable!(),
        }
        // Wait for the real asynchronous cache before taking a deterministic image.
        editor.refresh_inbox(true);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while editor.inbox.items.len() < 3 && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
            editor.refresh_inbox(false);
        }
        assert_eq!(editor.inbox.items.len(), 3);
        let mut atlas = crate::multiverse::shot::Atlas::default();
        for frame in 0..6 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1440.0, 1000.0))),
                    time: Some(1.0 + frame as f64 * 0.1),
                    ..Default::default()
                },
                |ctx| editor.frame(ctx),
            );
            atlas.absorb(&output);
            if frame == 5 {
                crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                    .save_png(destination.join(format!("{view}.png")))
                    .unwrap();
            }
        }
    }
    let _ = std::fs::remove_dir_all(store);
}
