use super::*;

#[derive(Clone, Copy, Debug)]
enum Surface {
    Home,
    Workspace,
    MultiverseHome,
    FullWorkspace,
}

struct Harness {
    ctx: egui::Context,
    studio: Studio,
    surface: Surface,
    other: String,
    time: f64,
}

impl Harness {
    fn new(surface: Surface) -> Self {
        let store = tests::scratch(&format!("composer-focus-{surface:?}"));
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.voice = false;
        studio.model = "sim".into();
        studio.draft = "Keep this draft".into();
        Self {
            ctx: crate::test_context(),
            studio,
            surface,
            other: "Another text field".into(),
            time: 0.0,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.time += 0.1;
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 1000.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.other).id_salt("other-input"));
                    // A toolbar above a home composer can gain content while
                    // another part of the app updates. It must not rename it.
                    if let Some(note) = &self.studio.notice {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(Ink::load().danger, note);
                            let _ = ui.small_button("Dismiss");
                        });
                    }
                    match self.surface {
                        Surface::FullWorkspace => {
                            self.studio.header(ui, Ink::load());
                            self.studio.workspace_face(ui, Ink::load());
                        }
                        Surface::Home => self.studio.abraxas_chat(ui, Ink::load(), 400.0),
                        Surface::Workspace => self.studio.abraxas_panel(ui, Ink::load()),
                        Surface::MultiverseHome => self.studio.home_ask(ui, Ink::load()),
                    }
                });
            },
        )
    }

    fn click_text(&mut self, wanted: &str) -> egui::Id {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        let output = self.frame(vec![]);
        let at = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == wanted => {
                    let rect = t
                        .galley
                        .rect
                        .translate(t.pos.to_vec2())
                        .intersect(s.clip_rect);
                    rect.is_positive().then(|| rect.center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{wanted:?} is visible on {:?}", self.surface));
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        self.frame(vec![]);
        self.ctx
            .memory(|m| m.focused())
            .expect("clicked text field has focus")
    }

    fn update(&mut self, n: usize) {
        self.studio.upward.reply_to = n.is_multiple_of(2).then(|| "report-42".into());
        self.studio.notice = n
            .is_multiple_of(2)
            .then(|| "New background activity".into());
        self.studio.mirrored_queue = if n.is_multiple_of(2) {
            VecDeque::from([QueuedAsk {
                id: "queued".into(),
                message: "Next instruction".into(),
                model: "sim".into(),
                at: 1,
            }])
        } else {
            VecDeque::new()
        };
        self.studio.conversation.push(Line {
            from_user: false,
            from_universe: n.is_multiple_of(2),
            text: format!("Background answer {n}"),
            at: n as u64,
            rite: None,
            acts: vec![],
            updates: vec![],
        });
        self.studio.scheduled_jobs = if n.is_multiple_of(2) {
            vec![json!({"status":"running"})]
        } else {
            vec![]
        };
        self.studio.oracle_activity = format!("Inspecting file {n}");
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.studio.await_reading(true);
        let _ = std::fs::remove_dir_all(&self.studio.store);
    }
}

fn retains_draft_and_caret(surface: Surface) {
    let mut h = Harness::new(surface);
    let id = h.click_text("Keep this draft");
    let mut state = egui::TextEdit::load_state(&h.ctx, id).unwrap();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(4),
        )));
    state.store(&h.ctx, id);
    let mut expected = h.studio.draft.clone();
    for n in 0..6 {
        let cursor = egui::TextEdit::load_state(&h.ctx, id)
            .unwrap()
            .cursor
            .char_range();
        h.update(n);
        for _ in 0..3 {
            h.frame(vec![]);
        }
        assert_eq!(
            h.ctx.memory(|m| m.focused()),
            Some(id),
            "{surface:?}: background update {n} took focus"
        );
        assert_eq!(
            egui::TextEdit::load_state(&h.ctx, id)
                .unwrap()
                .cursor
                .char_range(),
            cursor,
            "caret moved"
        );
        h.frame(vec![egui::Event::Text("!".into())]);
        expected.insert(4 + n, '!');
        assert_eq!(h.studio.draft, expected, "typing still reaches the draft");
    }
    let other = h.click_text("Another text field");
    assert_ne!(id, other);
    h.update(8);
    h.frame(vec![]);
    h.frame(vec![egui::Event::Text("?".into())]);
    assert_eq!(
        h.ctx.memory(|m| m.focused()),
        Some(other),
        "intentional focus changes remain respected"
    );
    assert!(h.other.contains('?'));
    assert_eq!(h.studio.draft, expected);
}

#[test]
fn full_workspace_composer_keeps_focus_through_background_updates() {
    retains_draft_and_caret(Surface::FullWorkspace);
}

#[test]
fn workspace_composer_keeps_focus_through_background_updates() {
    retains_draft_and_caret(Surface::Workspace);
}

#[test]
fn home_composer_keeps_focus_through_background_updates() {
    retains_draft_and_caret(Surface::Home);
}

#[test]
fn multiverse_home_composer_keeps_focus_through_background_updates() {
    retains_draft_and_caret(Surface::MultiverseHome);
}

#[test]
fn conversation_detaches_into_a_native_window_and_returns_with_live_messages() {
    detached_conversation(Surface::Workspace);
    detached_conversation(Surface::Home);
}

fn detached_conversation(surface: Surface) {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };

    fn label(output: &egui::FullOutput, wanted: &str) -> Option<egui::Pos2> {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == wanted => {
                Some(text.galley.rect.translate(text.pos.to_vec2()).center())
            }
            _ => None,
        })
    }
    fn pointer(at: egui::Pos2, button: egui::PointerButton, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    let mut h = Harness::new(surface);
    let draft_id = h.click_text("Keep this draft");

    h.studio.conversation.push(Line {
        from_user: true,
        from_universe: false,
        text: "A live conversation".into(),
        at: 1,
        rite: None,
        acts: vec![],
        updates: vec![],
    });
    // Exercise the native viewport boundary without needing a display server.
    let window = Arc::new(Mutex::new(None));
    let observed = window.clone();
    let close = Arc::new(AtomicBool::new(false));
    let closing = close.clone();
    let native_events = Arc::new(Mutex::new(Vec::new()));
    let events = native_events.clone();
    h.ctx.set_embed_viewports(false);
    egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        let egui::ImmediateViewport {
            ids,
            builder,
            mut viewport_ui_cb,
        } = viewport;
        let input = egui::RawInput {
            events: std::mem::take(&mut *events.lock().unwrap()),
            viewport_id: ids.this,
            viewports: std::iter::once((
                ids.this,
                egui::ViewportInfo {
                    parent: Some(ids.parent),
                    title: builder.title.clone(),
                    focused: Some(true),
                    events: if closing.load(Ordering::Relaxed) {
                        vec![egui::ViewportEvent::Close]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
            ))
            .collect(),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                builder.inner_size.unwrap_or(egui::vec2(640.0, 500.0)),
            )),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| viewport_ui_cb(ctx));
        *observed.lock().unwrap() = Some((builder.title, output));
    });
    let output = h.frame(vec![]);
    let at = label(&output, "Conversation").expect("conversation header is visible");
    h.frame(pointer(at, egui::PointerButton::Secondary, true));
    h.frame(pointer(at, egui::PointerButton::Secondary, false));
    let menu = h.frame(vec![]);
    let detach = label(&menu, "Give it a window of its own")
        .expect("the Conversation header must offer its own window");
    h.frame(pointer(detach, egui::PointerButton::Primary, true));
    h.frame(pointer(detach, egui::PointerButton::Primary, false));
    for _ in 0..3 {
        h.frame(vec![]);
    }
    let main = h.frame(vec![]);
    {
        let captured = window.lock().unwrap();
        let (title, native) = captured.as_ref().expect("a native window was opened");
        assert_eq!(title.as_deref(), Some("Conversation"));
        assert!(label(native, "A live conversation").is_some());
        assert!(label(&main, "A live conversation").is_none());
        assert!(label(native, "Keep this draft").is_some());
        assert!(label(&main, "Keep this draft").is_none());
    }
    let input_at = label(
        &window.lock().unwrap().as_ref().unwrap().1,
        "Keep this draft",
    )
    .unwrap();
    for pressed in [true, false] {
        *native_events.lock().unwrap() = pointer(input_at, egui::PointerButton::Primary, pressed);
        h.frame(vec![]);
    }
    let mut state = egui::TextEdit::load_state(&h.ctx, draft_id).unwrap();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(4),
        )));
    state.store(&h.ctx, draft_id);
    *native_events.lock().unwrap() = vec![egui::Event::Text("!".into())];
    h.frame(vec![]);
    assert_eq!(
        h.studio.draft, "Keep! this draft",
        "typing goes to the detached composer"
    );
    let caret = egui::TextEdit::load_state(&h.ctx, draft_id)
        .unwrap()
        .cursor
        .char_range();
    h.studio.conversation.push(Line {
        from_user: true,
        from_universe: false,
        text: "Arrived while detached".into(),
        at: 2,
        rite: None,
        acts: vec![],
        updates: vec![],
    });
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert!(label(
        &window.lock().unwrap().as_ref().unwrap().1,
        "Arrived while detached"
    )
    .is_some());
    close.store(true, Ordering::Relaxed);
    h.frame(vec![]);
    *window.lock().unwrap() = None;
    let returned = h.frame(vec![]);
    assert!(
        window.lock().unwrap().is_none(),
        "closing returns the panel to its dock"
    );
    assert!(label(&returned, "Arrived while detached").is_some());
    assert_eq!(h.studio.draft, "Keep! this draft");
    assert_eq!(
        egui::TextEdit::load_state(&h.ctx, draft_id)
            .unwrap()
            .cursor
            .char_range(),
        caret
    );
}

#[test]
fn closing_with_keep_working_hides_and_reopens_the_same_runtime() {
    let store = tests::scratch("background-close");
    let mut studio = Studio::open_in(store.clone());
    studio.oracle_session_dir = store.join("sessions");
    studio.voice = false;
    studio.draft = "An unfinished instruction".into();
    let (tx, rx) = channel();
    studio.oracle = Some((rx, Instant::now()));
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    studio.oracle_cancel = Some(cancel.clone());
    studio
        .app_control(&json!({"action":"keep_working","on":true}))
        .unwrap();
    let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
    editor.abraxas = Some(Box::new(studio));
    let ctx = crate::test_context();
    let mut input = egui::RawInput::default();
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    let output = ctx.run(input, |ctx| editor.request_window_close(ctx, false));
    let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(commands.contains(&egui::ViewportCommand::Visible(false)));
    assert!(!commands.contains(&egui::ViewportCommand::Close));
    assert!(editor.window_hidden);
    assert!(!editor.close_confirmed);
    assert!(editor.confirmation.is_none());
    assert!(!cancel.load(std::sync::atomic::Ordering::Relaxed));
    assert!(editor.abraxas.as_ref().unwrap().oracle.is_some());
    assert_eq!(
        editor.abraxas.as_ref().unwrap().draft,
        "An unfinished instruction"
    );
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        editor.set_window_visible(ctx, true)
    });
    assert!(output.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::Visible(true)));
    assert!(!editor.window_hidden);
    assert!(editor.abraxas.as_ref().unwrap().oracle.is_some());
    drop(tx);
    drop(editor);
    std::fs::remove_dir_all(store).unwrap();
}

#[test]
fn an_alert_arriving_during_typing_keeps_each_character_once() {
    let mut h = Harness::new(Surface::FullWorkspace);
    let id = h.click_text("Keep this draft");
    let mut state = egui::TextEdit::load_state(&h.ctx, id).unwrap();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(4),
        )));
    state.store(&h.ctx, id);
    for n in 0..6 {
        h.update(n);
        h.frame(vec![egui::Event::Text("!".into())]);
        assert_eq!(h.ctx.memory(|memory| memory.focused()), Some(id));
        assert_eq!(
            h.studio.draft,
            format!("Keep{} this draft", "!".repeat(n + 1))
        );
    }
}

/// A Map given a window of its own keeps its controls: the inspector it opens
/// is drawn inside that window's pass, never in the window the rest of the
/// place lives in.
#[test]
fn a_map_in_its_own_window_draws_its_inspector_there() {
    use std::sync::{Arc, Mutex};
    fn has(output: &egui::FullOutput, wanted: &[&str]) -> bool {
        output.shapes.iter().any(|shape| {
            matches!(&shape.shape,
            egui::Shape::Text(text) if wanted.contains(&text.galley.text()))
        })
    }
    let store = tests::scratch("map-own-window");
    let mut studio = Studio::open_in(store);
    studio.tree.mode = tree::Mode::Map;
    studio.map_inspector = true;
    let ctx = crate::test_context();
    ctx.set_embed_viewports(false);
    let native = Arc::new(Mutex::new(None));
    let observed = native.clone();
    egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        let egui::ImmediateViewport {
            ids,
            mut viewport_ui_cb,
            ..
        } = viewport;
        let input = egui::RawInput {
            viewport_id: ids.this,
            viewports: std::iter::once((
                ids.this,
                egui::ViewportInfo {
                    parent: Some(ids.parent),
                    focused: Some(true),
                    ..Default::default()
                },
            ))
            .collect(),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 800.0),
            )),
            ..Default::default()
        };
        *observed.lock().unwrap() = Some(ctx.run(input, |ctx| viewport_ui_cb(ctx)));
    });
    let away = egui::ViewportId::from_hash_of("map-window");
    let screen = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1200.0, 900.0),
        )),
        ..Default::default()
    };
    let mut main = None;
    for _ in 0..3 {
        main = Some(ctx.run(screen.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                studio.home_viewport = ui.ctx().viewport_id();
                studio.map_away = None;
                ui.ctx().show_viewport_immediate(
                    away,
                    egui::ViewportBuilder::default().with_title("Map"),
                    |ctx, _| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| studio.tree_section(ui, Ink::load(), 600.0));
                    },
                );
                if studio.map_away.is_none() {
                    studio.map_inspector_ui(ui.ctx(), Ink::load());
                }
            });
        }));
    }
    let controls = ["Details & controls", "Controls"];
    let native = native.lock().unwrap();
    let native = native
        .as_ref()
        .expect("the Map was drawn in a native window");
    assert_eq!(studio.map_away, Some(away), "the Map knows it is away");
    assert!(
        has(native, &controls),
        "the inspector opens in the Map's own window"
    );
    assert!(
        !has(main.as_ref().unwrap(), &controls),
        "and not in the main window"
    );
}
