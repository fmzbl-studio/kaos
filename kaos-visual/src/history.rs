//! What was sent, recalled with ↑ and ↓ — in every chat box of the window.
//!
//! A shell's rule, which the terminal chat already keeps: ↑ on the first line
//! of the box brings back the message sent before, ↓ on the last line walks
//! forward again, and walking past the newest gives back whatever was being
//! written when the walk began. A box with the cursor in the middle of a
//! multi-line draft moves the cursor as it always did.
//!
//! Each kind of chat keeps its own history on disk, so what you asked God is
//! not what comes back when you ask Abraxas. The main chat's is the terminal
//! chat's own file (`~/.kaos_history`, JSON lines), so the two share one.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use eframe::egui;

/// How many sent messages each kind of chat remembers.
const KEPT: usize = 1000;

/// Which history a box reads and writes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Chat {
    /// The Chat tab, and the terminal chat.
    Kaos,
    /// Every box that speaks to Abraxas: Home, the Multiverse and its panels,
    /// and the Abraxas box inside a God.
    Abraxas,
    /// A God's own chat, from its front page or its workspace.
    God,
}

impl Chat {
    fn file(self) -> PathBuf {
        let home = std::env::var_os("KAOS_HISTORY_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        match self {
            Self::Kaos => home.join(".kaos_history"),
            Self::Abraxas => home.join(".kaos_history.d").join("abraxas"),
            Self::God => home.join(".kaos_history.d").join("god"),
        }
    }
}

fn store() -> &'static Mutex<HashMap<Chat, Vec<String>>> {
    static STORE: OnceLock<Mutex<HashMap<Chat, Vec<String>>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Everything a kind of chat has sent, oldest first.
pub(crate) fn entries(chat: Chat) -> Vec<String> {
    let Ok(mut store) = store().lock() else {
        return Vec::new();
    };
    store
        .entry(chat)
        .or_insert_with(|| {
            std::fs::read_to_string(chat.file())
                .unwrap_or_default()
                .lines()
                .map(|line| {
                    serde_json::from_str::<String>(line).unwrap_or_else(|_| line.to_string())
                })
                .filter(|entry| !entry.trim().is_empty())
                .collect()
        })
        .clone()
}

/// Keep a message that was just sent. Blank messages and a repeat of the
/// last one are not kept twice.
pub(crate) fn remember(chat: Chat, text: &str) {
    let text = text.trim_end();
    if text.trim().is_empty() {
        return;
    }
    let mut kept = entries(chat);
    if kept.last().is_some_and(|last| last == text) {
        return;
    }
    kept.push(text.to_string());
    let from = kept.len().saturating_sub(KEPT);
    kept.drain(..from);
    // A test that sends a message through a chat must not write into the
    // history of the person running the tests.
    let on_disk = !cfg!(test) || std::env::var_os("KAOS_HISTORY_DIR").is_some();
    let path = chat.file();
    if !on_disk {
    } else if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if !on_disk {
    } else if from > 0 {
        // Trimmed back to what is kept, so the file does not grow forever.
        let body: String = kept
            .iter()
            .filter_map(|entry| serde_json::to_string(entry).ok())
            .map(|line| line + "\n")
            .collect();
        let _ = std::fs::write(&path, body);
    } else if let Ok(line) = serde_json::to_string(text) {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
    if let Ok(mut store) = store().lock() {
        store.insert(chat, kept);
    }
}

/// Where one box is in its walk through history.
#[derive(Clone, Default)]
struct Walk {
    /// The entry showing, or `None` when the box holds its own draft.
    at: Option<usize>,
    /// The draft the walk began from.
    stash: String,
    /// The text edit this walk belongs to, learned from its last frame.
    id: Option<egui::Id>,
    /// Put the cursor at the end on the next frame.
    to_end: bool,
}

fn walk_id(chat: Chat, salt: impl std::hash::Hash) -> egui::Id {
    egui::Id::new(("kaos-history", chat, salt))
}

/// Call before adding the box: an ↑ or ↓ meant for history is taken here,
/// before the text edit can move its cursor with it, and the box's text is
/// replaced. `salt` tells apart two boxes of the same kind.
pub(crate) fn before(ui: &mut egui::Ui, chat: Chat, salt: impl std::hash::Hash, text: &mut String) {
    let key = walk_id(chat, salt);
    let ctx = ui.ctx().clone();
    let mut walk: Walk = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    let Some(id) = walk.id else { return };
    // Typing over a recalled message makes it the draft.
    if let Some(at) = walk.at {
        if entries(chat).get(at).is_none_or(|entry| entry != text) {
            walk.at = None;
            ctx.data_mut(|d| d.insert_temp(key, walk.clone()));
        }
    }
    if !ctx.memory(|m| m.has_focus(id)) {
        return;
    }
    let (up, down) = ctx.input(|i| {
        let plain = i.modifiers.is_none();
        (
            plain && i.key_pressed(egui::Key::ArrowUp),
            plain && i.key_pressed(egui::Key::ArrowDown),
        )
    });
    if !up && !down {
        return;
    }
    let cursor = egui::text_edit::TextEditState::load(&ctx, id)
        .and_then(|state| state.cursor.char_range())
        .filter(|range| range.primary == range.secondary)
        .map(|range| range.primary.index);
    let Some(cursor) = cursor else { return };
    let first_line = !text.chars().take(cursor).any(|c| c == '\n');
    let last_line = !text.chars().skip(cursor).any(|c| c == '\n');
    let kept = entries(chat);
    let next = if up && first_line && !kept.is_empty() {
        let at = match walk.at {
            None => {
                walk.stash = text.clone();
                kept.len() - 1
            }
            Some(at) => at.saturating_sub(1),
        };
        Some((Some(at), kept[at].clone(), egui::Key::ArrowUp))
    } else if down && last_line {
        match walk.at {
            Some(at) if at + 1 < kept.len() => {
                Some((Some(at + 1), kept[at + 1].clone(), egui::Key::ArrowDown))
            }
            Some(_) => Some((None, std::mem::take(&mut walk.stash), egui::Key::ArrowDown)),
            None => None,
        }
    } else {
        None
    };
    if let Some((at, shown, key_used)) = next {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key_used));
        *text = shown;
        walk.at = at;
        walk.to_end = true;
        ctx.data_mut(|d| d.insert_temp(key, walk));
    }
}

/// Call after adding the box, with what it answered and its text: the walk
/// learns which edit it belongs to, and a recalled message puts the cursor at
/// its end.
pub(crate) fn after(
    ui: &egui::Ui,
    chat: Chat,
    salt: impl std::hash::Hash,
    response: &egui::Response,
    text: &str,
) {
    let key = walk_id(chat, salt);
    let ctx = ui.ctx();
    let mut walk: Walk = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    walk.id = Some(response.id);
    if std::mem::take(&mut walk.to_end) {
        let mut state = egui::text_edit::TextEditState::load(ctx, response.id).unwrap_or_default();
        let end = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ctx, response.id);
    }
    ctx.data_mut(|d| d.insert_temp(key, walk));
}

/// A message was sent from this box: keep it, and end any walk.
pub(crate) fn sent(ctx: &egui::Context, chat: Chat, salt: impl std::hash::Hash, text: &str) {
    remember(chat, text);
    let key = walk_id(chat, salt);
    ctx.data_mut(|d| {
        let mut walk: Walk = d.get_temp(key).unwrap_or_default();
        walk.at = None;
        walk.stash.clear();
        d.insert_temp(key, walk);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ↑ recalls, ↑ again goes further back, ↓ walks forward, and ↓ past the
    /// newest gives back the draft — driven through a real egui frame.
    #[test]
    fn up_and_down_walk_what_was_sent_and_give_back_the_draft() {
        let dir = std::env::temp_dir().join(format!("kaos-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("KAOS_HISTORY_DIR", &dir);
        if let Ok(mut store) = store().lock() {
            store.remove(&Chat::God);
        }
        remember(Chat::God, "first");
        remember(Chat::God, "second");
        remember(Chat::God, "second");
        assert_eq!(entries(Chat::God), ["first", "second"]);

        let ctx = egui::Context::default();
        let mut text = String::from("draft");
        let frame = |text: &mut String, key: Option<egui::Key>| {
            let mut input = egui::RawInput::default();
            if let Some(key) = key {
                input.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    before(ui, Chat::God, "test", text);
                    let response = ui.add(egui::TextEdit::multiline(text).id_source("box"));
                    response.request_focus();
                    after(ui, Chat::God, "test", &response, text);
                });
            });
        };
        frame(&mut text, None);
        frame(&mut text, None);
        frame(&mut text, Some(egui::Key::ArrowUp));
        assert_eq!(text, "second");
        frame(&mut text, None);
        frame(&mut text, Some(egui::Key::ArrowUp));
        assert_eq!(text, "first");
        frame(&mut text, None);
        frame(&mut text, Some(egui::Key::ArrowDown));
        assert_eq!(text, "second");
        frame(&mut text, None);
        frame(&mut text, Some(egui::Key::ArrowDown));
        assert_eq!(text, "draft");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
