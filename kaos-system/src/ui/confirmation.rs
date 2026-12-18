//! Deferred UI confirmations. Only a user gesture queues an action; model
//! operations continue to call the underlying application methods directly.

pub type Action<T> = Box<dyn FnOnce(&mut T) + Send>;

/// Reserve keyboard and gesture input for the modal while the background
/// keeps painting and polling live work. Restored before drawing the modal.
pub struct BackgroundInput {
    ctx: egui::Context,
    saved: Option<egui::InputState>,
}

impl BackgroundInput {
    pub fn new(ctx: &egui::Context, blocked: bool) -> Self {
        let saved = blocked.then(|| {
            ctx.input_mut(|input| {
                let saved = input.clone();
                input.events.clear();
                input.raw.events.clear();
                input.keys_down.clear();
                input.modifiers = egui::Modifiers::NONE;
                input.pointer = Default::default();
                input.raw_scroll_delta = egui::Vec2::ZERO;
                input.smooth_scroll_delta = egui::Vec2::ZERO;
                saved
            })
        });
        Self {
            ctx: ctx.clone(),
            saved,
        }
    }
}

impl Drop for BackgroundInput {
    fn drop(&mut self) {
        if let Some(saved) = self.saved.take() {
            self.ctx.input_mut(|input| *input = saved);
        }
    }
}

pub struct Confirmation<T> {
    title: String,
    message: String,
    action: Action<T>,
}

impl<T> Confirmation<T> {
    pub fn ask(
        pending: &mut Option<Self>,
        title: impl Into<String>,
        message: impl Into<String>,
        action: impl FnOnce(&mut T) + Send + 'static,
    ) {
        if pending.is_none() {
            *pending = Some(Self {
                title: title.into(),
                message: message.into(),
                action: Box::new(action),
            });
        }
    }

    /// Returns the captured action exactly once, after explicit confirmation.
    pub fn show(pending: &mut Option<Self>, ctx: &egui::Context) -> Option<Action<T>> {
        let question = pending.as_ref()?;
        let mut confirmed = false;
        let mut cancelled = false;
        egui::Area::new(egui::Id::new(("confirmation-backdrop", ctx.viewport_id())))
            .order(egui::Order::Foreground)
            .fixed_pos(ctx.screen_rect().min)
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.painter()
                    .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(160));
                ui.allocate_rect(screen, egui::Sense::click_and_drag());
            });
        let window = egui::Window::new(&question.title)
            .id(egui::Id::new(("confirmation", ctx.viewport_id())))
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            // Fit the content: with vscroll off the window wraps the message
            // instead of stretching to the default 340x420 inner size, and the
            // max_size only bounds it when a message genuinely cannot fit.
            .max_size(egui::vec2(
                (ctx.screen_rect().width() - 64.0).clamp(180.0, 460.0),
                (ctx.screen_rect().height() - 48.0).max(96.0),
            ))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 64.0).clamp(180.0, 460.0));
                ui.label(&question.message);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    cancelled = ui.button("cancel · Esc").clicked();
                    confirmed = ui.button("confirm").clicked();
                });
            });
        if let Some(window) = window {
            ctx.move_to_top(window.response.layer_id);
        }
        cancelled |=
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if cancelled {
            pending.take();
            None
        } else if confirmed {
            pending.take().map(|question| question.action)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(
        ctx: &egui::Context,
        pending: &mut Option<Confirmation<Vec<u64>>>,
        state: &mut Vec<u64>,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                if let Some(action) = Confirmation::show(pending, ctx) {
                    action(state);
                }
            },
        )
    }

    fn button_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, label))
            .expect("visible button")
    }

    fn click(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn confirmation_requires_a_choice_and_executes_the_original_action_once() {
        let ctx = egui::Context::default();
        let mut pending = None;
        let mut state = Vec::new();
        Confirmation::ask(
            &mut pending,
            "Remove run?",
            "Remove run #12?",
            |state: &mut Vec<u64>| state.push(12),
        );
        Confirmation::ask(
            &mut pending,
            "Remove run?",
            "Remove run #99?",
            |state: &mut Vec<u64>| state.push(99),
        );
        for _ in 0..3 {
            frame(&ctx, &mut pending, &mut state, vec![]);
        }
        assert!(state.is_empty());
        // A click away does not authorize deletion.
        let backdrop = egui::pos2(10.0, 10.0);
        frame(&ctx, &mut pending, &mut state, click(backdrop, true));
        frame(&ctx, &mut pending, &mut state, click(backdrop, false));
        assert!(state.is_empty());
        assert!(pending.is_some());
        let output = frame(&ctx, &mut pending, &mut state, vec![]);
        let approve = button_position(&output, "confirm");
        frame(&ctx, &mut pending, &mut state, click(approve, true));
        frame(&ctx, &mut pending, &mut state, click(approve, false));
        assert_eq!(state, vec![12]);
        assert!(pending.is_none());
        frame(&ctx, &mut pending, &mut state, vec![]);
        assert_eq!(state, vec![12]);
    }

    #[test]
    fn confirmation_escape_is_reserved_for_cancel_and_preserves_the_background() {
        let ctx = egui::Context::default();
        let mut pending = None;
        Confirmation::ask(&mut pending, "Delete?", "Delete work?", |_: &mut ()| {
            panic!("cancel must not execute")
        });
        let mut background_keys = 0;
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                let shield = BackgroundInput::new(ctx, true);
                if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
                    background_keys += 1;
                }
                drop(shield);
                assert!(Confirmation::show(&mut pending, ctx).is_none());
            },
        );
        assert_eq!(background_keys, 0);
        assert!(pending.is_none());
    }
}
