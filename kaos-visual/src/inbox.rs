//! The person's inbox from Abraxas, with the same items on Home and in a tab.
use crate::{Editor, Ink, Pane};
use eframe::egui;
use kaos_universe::attention::{self, Change, InputRequest, Item, Priority};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Inbox {
    root: Option<PathBuf>,
    checked: Option<Instant>,
    pub(crate) items: Arc<Vec<Item>>,
    error: Option<String>,
    reading: Option<std::sync::mpsc::Receiver<Vec<Item>>>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter {
    #[default]
    NeedsYou,
    Attending,
    WithAbraxas,
    Unread,
    All,
    Done,
}
impl Filter {
    fn accepts(self, item: &Item) -> bool {
        match self {
            Self::NeedsYou => item.needs_you(),
            Self::Attending => item.status == "attending",
            Self::WithAbraxas => matches!(item.status.as_str(), "replied" | "working"),
            Self::Unread => item.unread,
            Self::All => true,
            Self::Done => item.status == "done",
        }
    }
}

#[derive(Default)]
pub(crate) struct InboxPane {
    filter: Filter,
    search: String,
    priority: Option<Priority>,
    selected: Option<String>,
    drafts: HashMap<String, String>,
}

#[derive(Debug)]
enum Action {
    Read(String),
    Attend(String),
    Unread(String),
    Done(String),
    Reopen(String),
    Reply(String, String),
    Priority(String, Priority),
    Chat,
}

impl Editor {
    pub(crate) fn refresh_inbox(&mut self, force: bool) {
        let root = self.abraxas.as_ref().map(|studio| studio.attention_root());
        if root != self.inbox.root {
            self.inbox.root = root.clone();
            self.inbox.reading = None;
            self.inbox.checked = None;
            self.inbox.items = Arc::default();
        }
        if let Some(items) = self
            .inbox
            .reading
            .as_ref()
            .and_then(|reading| reading.try_recv().ok())
        {
            self.inbox.reading = None;
            self.inbox.items = Arc::new(items);
        }
        if self.inbox.reading.is_some()
            || (!force
                && self
                    .inbox
                    .checked
                    .is_some_and(|at| at.elapsed() < Duration::from_millis(500)))
        {
            return;
        }
        let Some(root) = root else {
            return;
        };
        let (send, receive) = std::sync::mpsc::channel();
        self.inbox.reading = Some(receive);
        self.inbox.checked = Some(Instant::now());
        std::thread::spawn(move || {
            let items = attention::list(&root)
                .into_iter()
                .filter(Item::requires_input)
                .collect();
            let _ = send.send(items);
        });
    }

    fn cache_inbox_item(&mut self, root: PathBuf, item: Item) {
        // A completed mutation updates its one item immediately. An older
        // background read must not overwrite it with stale unread/priority state.
        if self.inbox.root.as_ref() != Some(&root) {
            self.inbox.items = Arc::default();
        }
        self.inbox.root = Some(root);
        self.inbox.reading = None;
        self.inbox.checked = None;
        let items = Arc::make_mut(&mut self.inbox.items);
        items.retain(|old| old.id != item.id);
        if item.requires_input() {
            items.push(item);
        }
        attention::sort_items(items);
    }

    pub(crate) fn inbox_count(&self) -> usize {
        self.inbox
            .items
            .iter()
            .filter(|item| item.needs_you())
            .count()
    }

    pub(crate) fn open_inbox(&mut self, selected: Option<String>) {
        self.refresh_inbox(true);
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Inbox(_)).then_some(tab.id));
        match existing {
            Some(id) => {
                self.tabs.select(id);
            }
            None => {
                self.tabs
                    .open("Abraxas Inbox", Pane::Inbox(InboxPane::default()));
            }
        }
        if let Some(Pane::Inbox(pane)) = self.tabs.active_mut() {
            pane.filter = Filter::All;
            pane.priority = None;
            pane.search.clear();
            if selected.is_some() {
                pane.selected = selected;
            }
        }
    }

    pub(crate) fn post_attention(&mut self, value: &Value) -> Result<Value, String> {
        let studio = self
            .abraxas
            .as_ref()
            .ok_or("Abraxas is not awake in this window")?;
        let title = value["title"]
            .as_str()
            .ok_or("attention.post needs a title")?;
        let message = value["message"]
            .as_str()
            .ok_or("attention.post needs a message")?;
        let item = attention::post(
            &studio.attention_root(),
            value["key"].as_str().unwrap_or_default(),
            InputRequest {
                kind: value["kind"].as_str().unwrap_or("question"),
                title,
                message,
                priority: Priority::parse(value["priority"].as_str().unwrap_or("normal"))?,
                reason: value["input_required_reason"].as_str().unwrap_or_default(),
            },
            {
                let mut context = studio.attention_context();
                context["posted_by"] = json!("agent");
                context
            },
        )?;
        let result = json!({"id":item.id,"status":"posted","item":item.saved()});
        self.cache_inbox_item(studio.attention_root(), item);
        Ok(result)
    }

    pub(crate) fn update_attention(&mut self, value: &Value) -> Result<Value, String> {
        let root = self
            .abraxas
            .as_ref()
            .ok_or("Abraxas is not awake in this window")?
            .attention_root();
        let id = value["id"]
            .as_str()
            .ok_or("attention.update needs an item id")?;
        let item = attention::update(&root, id, value)?;
        let result = item.saved();
        self.cache_inbox_item(root, item);
        Ok(json!({"item":result}))
    }

    pub(crate) fn inbox_tab(&mut self, ui: &mut egui::Ui) {
        self.refresh_inbox(false);
        ui.ctx().request_repaint_after(Duration::from_millis(100));
        let items = self.inbox.items.clone();
        let error = self.inbox.error.clone();
        let ink = self.ink;
        let Some(Pane::Inbox(pane)) = self.tabs.active_mut() else {
            return;
        };
        let action = pane.ui(ui, ink, &items, error.as_deref());
        if let Some(action) = action {
            if let Err(error) = self.inbox_action(action) {
                self.inbox.error = Some(error);
            }
        }
    }

    fn inbox_action(&mut self, action: Action) -> Result<(), String> {
        if matches!(action, Action::Chat) {
            self.open_home();
            return Ok(());
        }
        let root = self
            .inbox
            .root
            .as_ref()
            .ok_or("Abraxas is not awake in this window")?
            .clone();
        let (id, change) = match &action {
            Action::Read(id) => (id, Change::Read),
            Action::Attend(id) => (id, Change::Attend),
            Action::Unread(id) => (id, Change::Unread),
            Action::Done(id) => (id, Change::Done),
            Action::Reopen(id) => (id, Change::Reopen),
            Action::Reply(id, text) => (id, Change::Reply(text)),
            Action::Priority(id, priority) => (id, Change::Priority(*priority)),
            Action::Chat => unreachable!(),
        };
        let item = attention::change(&root, id, change)?;
        if matches!(action, Action::Reply(..)) {
            self.abraxas
                .as_mut()
                .ok_or("Abraxas is not awake in this window")?
                .resume_for_inbox_reply()?;
            if let Some(Pane::Inbox(pane)) = self.tabs.active_mut() {
                pane.drafts.remove(id);
            }
        }
        self.inbox.error = None;
        self.cache_inbox_item(root, item);
        Ok(())
    }
}

impl InboxPane {
    fn matches(&self, item: &Item) -> bool {
        item.requires_input()
            && self
                .priority
                .is_none_or(|priority| item.priority == priority)
            && (self.search.trim().is_empty()
                || format!(
                    "{} {} {} {}",
                    item.title, item.body, item.kind, item.input_required_reason
                )
                .to_lowercase()
                .contains(&self.search.trim().to_lowercase()))
    }

    fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        items: &[Item],
        error: Option<&str>,
    ) -> Option<Action> {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.heading("Abraxas Inbox");
        ui.label("Decisions, information, and approvals that need your input.");
        let mut action = None;
        let compact = ui.available_width() < 640.0;
        ui.horizontal_wrapped(|ui| {
            let filters = [
                (Filter::NeedsYou, "Needs you"),
                (Filter::Attending, "Attending"),
                (Filter::WithAbraxas, "With Abraxas"),
                (Filter::Unread, "Unread"),
                (Filter::All, "All"),
                (Filter::Done, "Done"),
            ];
            let labels: Vec<_> = filters
                .into_iter()
                .map(|(filter, label)| {
                    let count = items
                        .iter()
                        .filter(|item| self.matches(item) && filter.accepts(item))
                        .count();
                    (filter, format!("{label} ({count})"))
                })
                .collect();
            if compact {
                let selected = labels
                    .iter()
                    .find(|(filter, _)| *filter == self.filter)
                    .unwrap()
                    .1
                    .clone();
                egui::ComboBox::from_id_salt("inbox-state-filter")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for (filter, label) in labels {
                            ui.selectable_value(&mut self.filter, filter, label);
                        }
                    });
            } else {
                for (filter, label) in labels {
                    ui.selectable_value(&mut self.filter, filter, label);
                }
            }
            if ui.small_button("Open Abraxas chat").clicked() {
                action = Some(Action::Chat);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Priority");
            egui::ComboBox::from_id_salt("inbox-priority-filter")
                .selected_text(self.priority.map_or("All priorities", Priority::label))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.priority, None, "All priorities");
                    for priority in Priority::ALL {
                        ui.selectable_value(&mut self.priority, Some(priority), priority.label());
                    }
                });
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search messages…")
                .desired_width(f32::INFINITY),
        );
        if let Some(error) = error {
            ui.colored_label(ink.danger, error);
        }
        ui.separator();
        let wide = ui.available_width() >= 720.0;
        let panels = [
            crate::DockPanel::new(0, "Messages", [180.0, 100.0]),
            crate::DockPanel::new(1, "Message & reply", [220.0, 180.0]),
        ];
        crate::DockLayout::stored(
            ui,
            if wide {
                "attention-wide"
            } else {
                "attention-narrow"
            },
            || {
                if wide {
                    crate::DockLayout::columns(&[(0, 1.0), (1, 2.0)])
                } else {
                    crate::DockLayout::rows(&[(0, 1.0), (1, 2.0)])
                }
            },
            &panels,
            None,
            |ui, panel| {
                if panel == 0 {
                    egui::ScrollArea::vertical()
                        .id_salt("attention-list")
                        .min_scrolled_height(0.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let visible: Vec<_> = items
                                .iter()
                                .filter(|item| self.matches(item) && self.filter.accepts(item))
                                .collect();
                            if visible.is_empty() {
                                ui.label(if items.is_empty() {
                                    "Nothing needs your input. Abraxas handles routine work in chat."
                                } else {
                                    "No messages match this view."
                                });
                            }
                            for item in visible {
                                ui.push_id(&item.id, |ui| {
                                    let title = format!(
                                        "{}{}",
                                        if item.unread { "● " } else { "" },
                                        item.title
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(egui::RichText::new(title).strong())
                                                .selected(
                                                    self.selected.as_deref() == Some(&item.id),
                                                )
                                                .wrap(),
                                        )
                                        .clicked()
                                    {
                                        self.selected = Some(item.id.clone());
                                        if item.unread {
                                            action = Some(Action::Read(item.id.clone()));
                                        }
                                    }
                                    priority_label(ui, ink, item.priority);
                                    ui.small(format!(
                                        "{} · {} · {}",
                                        item.kind_label(),
                                        status(item),
                                        crate::timestamp::millis(item.updated_at)
                                    ));
                                    ui.separator();
                                });
                            }
                        });
                } else if let Some(item) = self.selected.as_ref().and_then(|id| {
                    // Keep the conversation open after sending a reply, while
                    // continuing to respect explicit search/priority filters.
                    items
                        .iter()
                        .find(|item| &item.id == id && self.matches(item))
                }) {
                    if item.unread && action.is_none() {
                        action = Some(Action::Read(item.id.clone()));
                    }
                    let draft = self.drafts.entry(item.id.clone()).or_default();
                    egui::TopBottomPanel::bottom(ui.id().with(("inbox-reply", &item.id)))
                        .resizable(false)
                        .show_inside(ui, |ui| {
                            let edit = ui.add(
                                egui::TextEdit::multiline(draft)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("Reply to Abraxas…"),
                            );
                            let shortcut = edit.has_focus()
                                && ui.input(|i| {
                                    i.modifiers.command && i.key_pressed(egui::Key::Enter)
                                });
                            ui.horizontal_wrapped(|ui| {
                                if (ui
                                    .add_enabled(
                                        !draft.trim().is_empty(),
                                        egui::Button::new("Send reply"),
                                    )
                                    .clicked()
                                    || shortcut)
                                    && !draft.trim().is_empty()
                                {
                                    action = Some(Action::Reply(item.id.clone(), draft.clone()));
                                }
                                ui.small("Ctrl+Enter · queued for Abraxas");
                            });
                        });
                    egui::ScrollArea::vertical()
                        .id_salt(("inbox-detail", &item.id))
                        .min_scrolled_height(0.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.heading(&item.title);
                            ui.small(format!(
                                "Abraxas · {} · {}",
                                item.kind_label(),
                                status(item)
                            ));
                            ui.horizontal_wrapped(|ui| {
                                if item.status == "open"
                                    && ui.button("I'm attending to this").clicked()
                                {
                                    action = Some(Action::Attend(item.id.clone()));
                                }
                                if item.status == "done" {
                                    if ui.button("Reopen").clicked() {
                                        action = Some(Action::Reopen(item.id.clone()));
                                    }
                                } else if ui.button("Mark done").clicked() {
                                    action = Some(Action::Done(item.id.clone()));
                                }
                                if ui.small_button("Mark unread").clicked() {
                                    action = Some(Action::Unread(item.id.clone()));
                                    self.selected = None;
                                }
                                if ui.small_button("Copy").clicked() {
                                    ui.ctx().copy_text(item.body.clone());
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Priority");
                                let mut priority = item.priority;
                                egui::ComboBox::from_id_salt(("inbox-priority", &item.id))
                                    .selected_text(priority.label())
                                    .show_ui(ui, |ui| {
                                        for option in Priority::ALL {
                                            ui.selectable_value(
                                                &mut priority,
                                                option,
                                                option.label(),
                                            );
                                        }
                                    });
                                if priority != item.priority {
                                    action = Some(Action::Priority(item.id.clone(), priority));
                                }
                            });
                            ui.label(format!(
                                "Why your input is needed: {}",
                                item.input_required_reason
                            ));
                            ui.separator();
                            if item.thread.is_empty() {
                                crate::god::render::reply_message(
                                    ui,
                                    &item.body,
                                    ink,
                                    None,
                                    Some(&crate::timestamp::millis(item.at)),
                                );
                            }
                            let width = ui.available_width();
                            crate::lazy::rows(
                                ui,
                                ("inbox-thread", &item.id),
                                item.thread.len(),
                                |n| {
                                    crate::lazy::key_of((
                                        n,
                                        item.thread[n]["at"].as_u64(),
                                        item.thread[n]["text"].as_str().map(str::len),
                                        item.thread[n]["reply"]
                                            .as_u64()
                                            .and_then(|index| item.replies.get(index as usize))
                                            .is_some_and(|reply| reply["pending"] == true),
                                    ))
                                },
                                |n| {
                                    crate::lazy::estimate_len(
                                        item.thread[n]["text"].as_str().map_or(0, str::len),
                                        width,
                                    ) + 30.0
                                },
                                |ui, n| {
                                    let message = &item.thread[n];
                                    ui.add_space(10.0);
                                    let text = message["text"].as_str().unwrap_or_default();
                                    if message["role"] == "user" {
                                        let pending = message["reply"]
                                            .as_u64()
                                            .and_then(|index| item.replies.get(index as usize))
                                            .is_some_and(|reply| reply["pending"] == true);
                                        ui.small(if pending {
                                            "You · waiting to be queued"
                                        } else {
                                            "You · sent to Abraxas"
                                        });
                                        crate::god::render::person_message(
                                            ui,
                                            text,
                                            ink,
                                            &crate::timestamp::millis(
                                                message["at"].as_u64().unwrap_or(0),
                                            ),
                                        );
                                    } else {
                                        ui.small("Abraxas");
                                        crate::god::render::reply_message(
                                            ui,
                                            text,
                                            ink,
                                            None,
                                            Some(&crate::timestamp::millis(
                                                message["at"].as_u64().unwrap_or(0),
                                            )),
                                        );
                                    }
                                },
                            );
                        });
                } else {
                    ui.label("Select a message to read it and reply.");
                }
            },
        );
        action
    }
}

fn priority_label(ui: &mut egui::Ui, ink: Ink, priority: Priority) {
    let color = match priority {
        Priority::Urgent => ink.danger,
        Priority::High => ink.accent,
        Priority::Normal => ink.ink,
        Priority::Low => ink.faint,
    };
    ui.colored_label(
        color,
        egui::RichText::new(format!("{} priority", priority.label()))
            .small()
            .strong(),
    );
}

fn status(item: &Item) -> &'static str {
    match item.status.as_str() {
        "done" => "Done",
        "replied" => "Reply queued for Abraxas",
        "working" => "With Abraxas",
        "attending" => "You're attending to this",
        _ if item.unread => "Unread",
        _ => "Open",
    }
}

/// Home shows three real pending items, with the full view one click away.
pub(crate) fn preview(ui: &mut egui::Ui, ink: Ink, items: &[Item]) -> Option<Option<String>> {
    let mut open = None;
    let pending: Vec<_> = items.iter().filter(|item| item.needs_you()).collect();
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("From Abraxas · {}", pending.len()));
        if ui.button("View all →").clicked() {
            open = Some(None);
        }
    });
    if pending.is_empty() {
        ui.colored_label(ink.faint, "Nothing needs your attention right now.");
    }
    for item in pending.into_iter().take(3) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            priority_label(ui, ink, item.priority);
            ui.small(format!("{} · {}", item.kind_label(), status(item)));
            if ui
                .add(
                    egui::Button::new(egui::RichText::new(&item.title).strong())
                        .wrap()
                        .frame(false),
                )
                .clicked()
            {
                open = Some(Some(item.id.clone()));
            }
            let excerpt: String = item.body.chars().take(110).collect();
            ui.add(
                egui::Label::new(if excerpt.len() < item.body.len() {
                    format!("{excerpt}…")
                } else {
                    excerpt
                })
                .wrap(),
            );
        });
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> Item {
        Item {
            id: id.into(),
            kind: "question".into(),
            title: format!("Question {id}"),
            body: "Which route should I use?".into(),
            priority: Priority::Normal,
            input_required_reason: "Only the person can choose the target.".into(),
            status: "open".into(),
            unread: false,
            at: kaos_universe::stamp(),
            updated_at: kaos_universe::stamp(),
            revision: 0,
            context: Value::Null,
            replies: vec![],
            thread: vec![],
            handed_at: 0,
        }
    }

    fn text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
        fn visit(shape: &egui::Shape, labels: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(text) => labels.push((
                    text.galley.text().into(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        visit(shape, labels);
                    }
                }
                _ => {}
            }
        }
        let mut labels = vec![];
        for shape in shapes {
            visit(&shape.shape, &mut labels);
        }
        labels
    }

    #[test]
    fn pending_reads_never_block_or_overwrite_a_local_priority_change() {
        crate::tests::scratch_session_store();
        let store =
            std::env::temp_dir().join(format!("kaos-inbox-async-{}", kaos_universe::stamp()));
        let mut editor = Editor::new(crate::Mandala::new());
        editor.abraxas = Some(Box::new(crate::multiverse::Studio::open_in(store.clone())));
        let root = editor.abraxas.as_ref().unwrap().attention_root();
        editor.inbox.root = Some(root.clone());
        let (send, receive) = std::sync::mpsc::channel();
        editor.inbox.reading = Some(receive);
        editor.refresh_inbox(false); // A blocking recv would deadlock this test.
        let mut updated = item("priority");
        updated.priority = Priority::Urgent;
        editor.cache_inbox_item(root, updated);
        assert!(send.send(vec![item("priority")]).is_err());
        assert_eq!(editor.inbox.items[0].priority, Priority::Urgent);
        drop(editor);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn inbox_home_preview_shows_three_items_and_view_all_opens_full_view() {
        let ctx = crate::test_context();
        let ink = Ink::in_mode(false);
        let items: Vec<_> = (0..5).map(|n| item(&n.to_string())).collect();
        let mut result = None;
        let mut draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        result = preview(ui, ink, &items);
                    });
                },
            )
        };
        draw(vec![]);
        let output = draw(vec![]);
        let labels = text_shapes(&output.shapes);
        for title in ["Question 0", "Question 1", "Question 2"] {
            assert!(labels.iter().any(|(text, _)| text == title));
        }
        assert!(!labels.iter().any(|(text, _)| text == "Question 3"));
        let pos = labels
            .iter()
            .find(|(text, _)| text == "View all →")
            .unwrap()
            .1
            .center();
        draw(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        draw(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(result, Some(None));
    }

    #[test]
    fn inbox_narrow_panel_keeps_reply_controls_inside_and_drafts_isolated() {
        for width in [320.0, 480.0, 1000.0] {
            let ctx = crate::test_context();
            let ink = Ink::in_mode(false);
            let mut first = item("first");
            first.body = format!(
                "{}\n\n{}",
                "Long reply with enough details to scroll. ".repeat(100),
                "verylongtoken".repeat(60)
            );
            let items = vec![first, item("second")];
            let mut pane = InboxPane {
                selected: Some("first".into()),
                ..Default::default()
            };
            pane.drafts.insert("first".into(), "First answer".into());
            pane.drafts.insert("second".into(), "Second answer".into());
            let mut action = None;
            let mut draw = |events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 760.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            action = pane.ui(ui, ink, &items, None);
                        });
                    },
                )
            };
            draw(vec![]);
            let output = draw(vec![]);
            let labels = text_shapes(&output.shapes);
            let rect = labels
                .iter()
                .find(|(text, _)| text == "Send reply")
                .expect("reply button")
                .1;
            assert!(
                rect.min.x >= 0.0 && rect.max.x <= width && rect.max.y <= 760.0,
                "reply clipped at {width}: {rect:?}"
            );
            let pos = rect.center();
            draw(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            draw(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert!(
                matches!(action, Some(Action::Reply(ref id, ref text)) if id == "first" && text == "First answer"),
                "reply action at width {width}: {action:?}"
            );
            assert_eq!(pane.drafts["second"], "Second answer");
        }
    }

    #[test]
    fn inbox_priority_and_search_filters_hide_unrelated_items_and_selected_detail() {
        let ctx = crate::test_context();
        let mut high = item("high");
        high.priority = Priority::High;
        let mut low = item("low");
        low.priority = Priority::Low;
        let mut noise = item("old-error");
        noise.input_required_reason.clear();
        let items = vec![high, low, noise];
        let mut pane = InboxPane {
            priority: Some(Priority::High),
            selected: Some("low".into()),
            ..Default::default()
        };
        pane.drafts.insert("low".into(), "My draft".into());
        let render = |pane: &mut InboxPane| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 760.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        pane.ui(ui, Ink::in_mode(false), &items, None);
                    });
                },
            )
        };
        render(&mut pane);
        let output = render(&mut pane);
        let labels = text_shapes(&output.shapes);
        assert!(labels.iter().any(|(text, _)| text == "Question high"));
        assert!(!labels
            .iter()
            .any(|(text, _)| text == "Question low" || text == "Question old-error"));
        assert_eq!(pane.selected.as_deref(), Some("low"));
        assert_eq!(pane.drafts["low"], "My draft");
        pane.search = "missing query".into();
        let labels = text_shapes(&render(&mut pane).shapes);
        assert!(labels
            .iter()
            .any(|(text, _)| text == "No messages match this view."));
    }

    #[test]
    fn inbox_api_requires_a_human_input_reason_and_persists_priority() {
        crate::tests::scratch_session_store();
        let store = std::env::temp_dir().join(format!(
            "kaos-inbox-api-{}-{}",
            std::process::id(),
            kaos_universe::stamp()
        ));
        let mut editor = Editor::new(crate::Mandala::new());
        editor.abraxas = Some(Box::new(crate::multiverse::Studio::open_in(store.clone())));
        let mut request = json!({"kind":"question","title":"Release target","message":"Which target should receive the release?","priority":"high","key":"target"});
        assert!(editor
            .post_attention(&request)
            .unwrap_err()
            .contains("input_required_reason"));
        request["input_required_reason"] = json!("The user has not chosen a release target.");
        request["priority"] = json!("invalid");
        assert!(editor
            .post_attention(&request)
            .unwrap_err()
            .contains("priority"));
        request["priority"] = json!("high");
        let saved = editor.post_attention(&request).unwrap();
        assert_eq!(saved["item"]["priority"], "high");
        assert_eq!(editor.inbox_count(), 1);
        editor
            .inbox_action(Action::Priority(
                saved["id"].as_str().unwrap().into(),
                Priority::Low,
            ))
            .unwrap();
        assert_eq!(editor.inbox.items[0].priority, Priority::Low);
        let id = saved["id"].as_str().unwrap().to_string();
        editor
            .inbox_action(Action::Reply(id.clone(), "Staging".into()))
            .unwrap();
        assert_eq!(
            editor.inbox_count(),
            0,
            "answered items stop competing for the person's attention"
        );
        let revision = editor.inbox.items[0].revision;
        editor.update_attention(&json!({"id":id,"revision":revision,"status":"open","priority":"urgent",
            "message":"Which maintenance window can I use?","input_required_reason":"Only you can approve a deployment time."})).unwrap();
        assert_eq!(editor.inbox_count(), 1);
        assert!(editor.inbox.items[0].unread);
        assert_eq!(editor.inbox.items[0].priority, Priority::Urgent);
        assert_eq!(editor.inbox.items[0].thread.len(), 3);
        request["kind"] = json!("message");
        assert!(editor.post_attention(&request).is_err());
        drop(editor);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn inbox_navigation_reuses_tab_and_filters_finished_items() {
        crate::tests::scratch_session_store();
        let mut editor = Editor::new(crate::Mandala::new());
        editor.open_inbox(Some("first".into()));
        let tab = editor.tabs.active_id();
        editor.open_inbox(Some("second".into()));
        assert_eq!(editor.tabs.active_id(), tab);
        assert_eq!(
            editor
                .tabs
                .iter()
                .filter(|tab| matches!(tab.content, Pane::Inbox(_)))
                .count(),
            1
        );
        assert!(
            matches!(editor.tabs.active(), Some(Pane::Inbox(pane)) if pane.selected.as_deref() == Some("second") && pane.filter == Filter::All)
        );
        let mut finished = item("done");
        finished.status = "done".into();
        assert!(!Filter::NeedsYou.accepts(&finished));
        assert!(Filter::Done.accepts(&finished));
        assert!(Filter::All.accepts(&finished));
    }
}
