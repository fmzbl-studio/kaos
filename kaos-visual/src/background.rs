//! Closing a view must not destroy the runtime when background work is enabled.

use crate::{Editor, Pane};
use eframe::egui;

impl Editor {
    pub(crate) fn keep_working_when_closed(&self) -> bool {
        self.abraxas
            .as_deref()
            .is_some_and(crate::multiverse::Studio::keeps_working_when_closed)
            || self.tabs.iter().any(|tab| {
                matches!(&tab.content,
                Pane::Multiverse(studio) if studio.keeps_working_when_closed())
            })
    }

    pub(crate) fn set_window_visible(&mut self, ctx: &egui::Context, visible: bool) {
        let changed = self.window_hidden == visible;
        self.window_hidden = !visible;
        if changed && self.app_window.is_some() {
            let state = self.app_state();
            if let Some(window) = &mut self.app_window {
                window.say_state(&state);
            }
        }
        // Keep the owning editor alive: attached agents, request handlers,
        // workspace locks and queued turns must continue on the same runtime.
        let viewports = ctx.input(|input| input.raw.viewports.keys().copied().collect::<Vec<_>>());
        for viewport in viewports {
            ctx.send_viewport_cmd_to(viewport, egui::ViewportCommand::Visible(visible));
        }
        if visible {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

pub(crate) fn reopen() -> bool {
    let Ok(state) = kaos_universe::app::state() else {
        return false;
    };
    if state["window_hidden"].as_bool() != Some(true) {
        return false;
    }
    kaos_universe::app::send(
        serde_json::json!({"do":"call","operation":{"op":"window.show"}}),
        std::time::Duration::from_secs(3),
    )
    .is_ok()
}
