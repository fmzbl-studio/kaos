//! The editor that belongs to a unit.
//!
//! Not a side panel. A panel puts what you are changing and the thing you
//! are changing it on in two different places, and on a floor where the
//! element's own face already shows its state that split is worse than
//! useless — you look at one and edit the other.
//!
//! So the editor is a small window anchored beside the element it
//! belongs to, and it holds only what a person actually sets. Everything
//! else about the element is derived and cannot be typed into.

use crate::spec::{cost, Effort, Element, Graph, NodeId};
use crate::ui::theme::Ink;

/// What the editor changed, for the application to apply.
pub enum Change {
    Label(String),
    Brief(String),
    Effort(Effort),
    Voices(u8),
    Scope(u8),
    Until(String),
    Rounds(u8),
    Lean(u8),
    Capture(bool),
    Context(Option<String>),
    Invariant(Option<String>),
    PolicyEffort(Option<Effort>),
    OutputLimit(Option<u32>),
    Remove,
    Close,
}

/// Draw the editor for one unit. Returns whatever the person changed.
pub fn show(
    ctx: &egui::Context,
    graph: &Graph,
    id: NodeId,
    at: egui::Pos2,
    ink: Ink,
) -> Vec<Change> {
    show_scoped(ctx, graph, id, at, ink, egui::Id::new("system-editor"))
}

/// Separate editor memory for each System workspace, even for matching node ids.
pub fn show_scoped(
    ctx: &egui::Context,
    graph: &Graph,
    id: NodeId,
    at: egui::Pos2,
    ink: Ink,
    scope: egui::Id,
) -> Vec<Change> {
    let mut edits = Vec::new();
    let Some(node) = graph.node(id) else {
        return vec![Change::Close];
    };
    let price = cost::of_node(graph, id);
    let whole = cost::of_graph(graph);

    egui::Window::new(node.element.kind())
        .id(scope.with(("editor", id)))
        .default_pos(at)
        .collapsible(false)
        .resizable(true)
        .vscroll(true)
        .title_bar(false)
        .frame(
            egui::Frame::none()
                .fill(ink.panel)
                .stroke(egui::Stroke::new(1.2, ink.ink))
                .inner_margin(egui::Margin::same(7.0)),
        )
        .default_size([238.0, 320.0])
        .min_size([200.0, 120.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(node.element.kind())
                        .size(11.0)
                        .color(ink.faint),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").clicked() {
                        edits.push(Change::Close);
                    }
                });
            });

            let mut label = node.label.clone();
            ui.label(egui::RichText::new("name").size(11.0).color(ink.faint));
            if ui.text_edit_singleline(&mut label).changed() {
                edits.push(Change::Label(label));
            }

            match &node.element {
                Element::Source { text } => {
                    ui.label(
                        egui::RichText::new("the request")
                            .size(11.0)
                            .color(ink.faint),
                    );
                    let mut t = text.clone();
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut t)
                                .desired_rows(3)
                                .hint_text("what is being asked"),
                        )
                        .changed()
                    {
                        edits.push(Change::Brief(t));
                    }
                    ui.label(
                        egui::RichText::new(
                            "Interpolated into the work, never fired on its own — so a request \
                             with a quote mark in it cannot change the shape of the program.",
                        )
                        .size(11.5)
                        .color(ink.faint),
                    );
                }
                Element::Agent { brief, .. }
                | Element::Author { brief, .. }
                | Element::Panel { brief, .. }
                | Element::Escalate { brief, .. }
                | Element::Verify { brief, .. }
                | Element::Refine { brief, .. } => {
                    ui.label(
                        egui::RichText::new("what it is asked to do")
                            .size(11.0)
                            .color(ink.faint),
                    );
                    let mut b = brief.clone();
                    if ui
                        .add(egui::TextEdit::multiline(&mut b).desired_rows(3))
                        .changed()
                    {
                        edits.push(Change::Brief(b));
                    }
                }
                Element::Router { question, .. } => {
                    ui.label(
                        egui::RichText::new("the question")
                            .size(11.0)
                            .color(ink.faint),
                    );
                    let mut q = question.clone();
                    if ui.text_edit_multiline(&mut q).changed() {
                        edits.push(Change::Brief(q));
                    }
                }
                Element::Recall { topic } => {
                    ui.label(egui::RichText::new("on what").size(11.0).color(ink.faint));
                    let mut t = topic.clone();
                    if ui.text_edit_singleline(&mut t).changed() {
                        edits.push(Change::Brief(t));
                    }
                }
                _ => {}
            }

            // ── the settings that move the price ────────────────────
            if let Element::Refine { until, .. } = &node.element {
                ui.label(egui::RichText::new("stop when").size(11.0).color(ink.faint));
                let mut u = until.clone();
                if ui.text_edit_singleline(&mut u).changed() {
                    edits.push(Change::Until(u));
                }
            }
            if let Element::Panel { voices, .. } = &node.element {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("approaches").size(11.0).color(ink.faint));
                    let mut n = *voices;
                    if ui.add(egui::Slider::new(&mut n, 2..=5)).changed() {
                        edits.push(Change::Voices(n));
                    }
                });
            }
            if let Element::Refine { rounds, .. } = &node.element {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("maximum passes").size(11.0).color(ink.faint));
                    let mut count = *rounds;
                    if ui.add(egui::Slider::new(&mut count, 1..=4)).changed() {
                        edits.push(Change::Rounds(count));
                    }
                });
            }
            if let Element::Router { lean, .. } = &node.element {
                ui.label(egui::RichText::new("route preference").size(11.0).color(ink.faint));
                let mut preference = *lean;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut preference, 0, "route A");
                    ui.selectable_value(&mut preference, 1, "choose fit");
                    ui.selectable_value(&mut preference, 2, "route B");
                });
                if preference != *lean {
                    edits.push(Change::Lean(preference));
                }
            }
            if let Element::Recorder { armed } = &node.element {
                let mut capture = *armed;
                if ui
                    .checkbox(&mut capture, "capture this system's completed Kaos runs")
                    .changed()
                {
                    edits.push(Change::Capture(capture));
                }
                ui.label(
                    egui::RichText::new(
                        "Capture stores the exact compiled Rebis, input, canonical run output, and price as an evaluation case.",
                    )
                    .size(11.5)
                    .color(ink.faint),
                );
            }
            if let Element::Policy(policy) = &node.element {
                let (space, gate, drive, limit) =
                    (&policy.context, &policy.gate, &policy.effort, &policy.limit);
                ui.separator();
                ui.label(egui::RichText::new("run policy").size(12.0).color(ink.dim));
                let mut context_enabled = space.is_some();
                if ui.checkbox(&mut context_enabled, "shared context").changed() {
                    edits.push(Change::Context(if context_enabled {
                        Some(
                            space
                                .clone()
                                .unwrap_or_else(|| "Carry the request and established context through every stage.".into()),
                        )
                    } else {
                        None
                    }));
                }
                if context_enabled {
                    let mut value = space.clone().unwrap_or_default();
                    if ui
                        .add(egui::TextEdit::multiline(&mut value).desired_rows(2))
                        .changed()
                    {
                        edits.push(Change::Context(Some(value)));
                    }
                }
                let mut invariant_enabled = gate.is_some();
                if ui.checkbox(&mut invariant_enabled, "invariant").changed() {
                    edits.push(Change::Invariant(if invariant_enabled {
                        Some(
                            gate
                                .clone()
                                .unwrap_or_else(|| "Preserve every explicit requirement from the request.".into()),
                        )
                    } else {
                        None
                    }));
                }
                if invariant_enabled {
                    let mut value = gate.clone().unwrap_or_default();
                    if ui
                        .add(egui::TextEdit::multiline(&mut value).desired_rows(2))
                        .changed()
                    {
                        edits.push(Change::Invariant(Some(value)));
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("policy effort").size(11.0).color(ink.faint));
                    let mut selected = drive.map_or(0, |effort| effort.index() + 1);
                    egui::ComboBox::from_id_salt(("policy-effort", id))
                        .selected_text(["off", "low", "med", "high", "max"][selected])
                        .show_ui(ui, |ui| {
                            for (index, name) in ["off", "low", "med", "high", "max"]
                                .iter()
                                .enumerate()
                            {
                                ui.selectable_value(&mut selected, index, *name);
                            }
                        });
                    let chosen = (selected > 0).then(|| Effort::from_index(selected - 1));
                    if chosen != *drive {
                        edits.push(Change::PolicyEffort(chosen));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("output contract").size(11.0).color(ink.faint));
                    let mut selected = match limit {
                        None => 0,
                        Some(0..=256) => 1,
                        Some(257..=512) => 2,
                        Some(513..=1024) => 3,
                        Some(_) => 4,
                    };
                    egui::ComboBox::from_id_salt(("policy-limit", id))
                        .selected_text(["unbounded", "256 chars", "512 chars", "1024 chars", "2048 chars"][selected])
                        .show_ui(ui, |ui| {
                            for (index, name) in ["unbounded", "256 chars", "512 chars", "1024 chars", "2048 chars"]
                                .iter()
                                .enumerate()
                            {
                                ui.selectable_value(&mut selected, index, *name);
                            }
                        });
                    let chosen = [None, Some(256), Some(512), Some(1024), Some(2048)][selected];
                    if chosen != *limit {
                        edits.push(Change::OutputLimit(chosen));
                    }
                });
            }
            if let Element::Author { scope, .. } = &node.element {
                ui.label(egui::RichText::new("scope").size(11.0).color(ink.faint));
                let mut s = *scope;
                egui::ComboBox::from_id_salt(("scope", id))
                    .selected_text(
                        ["chains only", "adds choice", "adds products", "everything"][s as usize],
                    )
                    .show_ui(ui, |ui| {
                        for (i, name) in
                            ["chains only", "adds choice", "adds products", "everything"]
                                .iter()
                                .enumerate()
                        {
                            ui.selectable_value(&mut s, i as u8, *name);
                        }
                    });
                if s != *scope {
                    edits.push(Change::Scope(s));
                }
                ui.label(
                    egui::RichText::new(
                        "What it may reach for when it writes its own program. Narrow it and it \
                         can only write chains.",
                    )
                    .size(11.5)
                    .color(ink.faint),
                );
            }
            if let Some(effort) = current_effort(&node.element) {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("deliberation")
                            .size(11.0)
                            .color(ink.faint),
                    );
                    for rung in Effort::ALL {
                        if ui
                            .selectable_label(effort == rung, rung.label())
                            .on_hover_text(format!(
                                "×{} per call. Changes what each call costs, never how many run.",
                                rung.weight()
                            ))
                            .clicked()
                        {
                            edits.push(Change::Effort(rung));
                        }
                    }
                });
            }

            ui.separator();
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("this block").size(12.0).color(ink.dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(if price.is_free() {
                            "free".to_string()
                        } else {
                            format!("{} calls", price.fires)
                        })
                        .size(12.0)
                        .monospace()
                        .color(ink.price(price.fires)),
                    );
                });
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("whole system").size(12.0).color(ink.dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!("{} calls", whole.fires))
                            .size(12.0)
                            .monospace()
                            .color(ink.price(whole.fires)),
                    );
                });
            });
            ui.label(
                egui::RichText::new(node.element.note())
                    .size(11.5)
                    .color(ink.faint),
            );
            if ui.button("remove").clicked() {
                edits.push(Change::Remove);
            }
        });
    edits
}

fn current_effort(kind: &Element) -> Option<Effort> {
    match kind {
        Element::Agent { effort, .. }
        | Element::Panel { effort, .. }
        | Element::Escalate { effort, .. }
        | Element::Verify { effort, .. } => Some(*effort),
        _ => None,
    }
}

/// Apply an edit. Here rather than in the window so the application stays
/// the only thing that mutates the graph.
pub fn apply(graph: &mut Graph, id: NodeId, edit: &Change) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    match edit {
        Change::Label(l) => node.label = l.clone(),
        Change::Brief(text) => match &mut node.element {
            Element::Source { text: t } => *t = text.clone(),
            Element::Agent { brief, .. }
            | Element::Author { brief, .. }
            | Element::Panel { brief, .. }
            | Element::Escalate { brief, .. }
            | Element::Verify { brief, .. }
            | Element::Refine { brief, .. } => *brief = text.clone(),
            Element::Router { question, .. } => *question = text.clone(),
            Element::Recall { topic } => *topic = text.clone(),
            _ => {}
        },
        Change::Effort(e) => match &mut node.element {
            Element::Agent { effort, .. }
            | Element::Panel { effort, .. }
            | Element::Escalate { effort, .. }
            | Element::Verify { effort, .. } => *effort = *e,
            _ => {}
        },
        Change::Voices(n) => {
            if let Element::Panel { voices, .. } = &mut node.element {
                *voices = (*n).clamp(2, 5);
            }
        }
        Change::Scope(s) => {
            if let Element::Author { scope, .. } = &mut node.element {
                *scope = (*s).min(3);
            }
        }
        Change::Until(u) => {
            if let Element::Refine { until, .. } = &mut node.element {
                *until = u.clone();
            }
        }
        Change::Rounds(rounds) => {
            if let Element::Refine {
                rounds: current, ..
            } = &mut node.element
            {
                *current = (*rounds).clamp(1, 4);
            }
        }
        Change::Lean(lean) => {
            if let Element::Router { lean: current, .. } = &mut node.element {
                *current = (*lean).min(2);
            }
        }
        Change::Capture(armed) => {
            if let Element::Recorder { armed: current } = &mut node.element {
                *current = *armed;
            }
        }
        Change::Context(context) => {
            if let Element::Policy(policy) = &mut node.element {
                policy.context = context.clone();
            }
        }
        Change::Invariant(invariant) => {
            if let Element::Policy(policy) = &mut node.element {
                policy.gate = invariant.clone();
            }
        }
        Change::PolicyEffort(effort) => {
            if let Element::Policy(policy) = &mut node.element {
                policy.effort = *effort;
            }
        }
        Change::OutputLimit(limit) => {
            if let Element::Policy(policy) = &mut node.element {
                policy.limit = *limit;
            }
        }
        Change::Remove | Change::Close => {}
    }
}
