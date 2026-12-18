//! The chat: the agent that builds the floor.
//!
//! Not a sidebar that answers questions about the system — the thing that
//! *makes* it. You say what you want and elements appear, wired and
//! briefed, so the conversation and the machine are one activity.
//!
//! The pane holds the transcript and the box you type in. What an answer
//! *means* — which edits it asked for — belongs to
//! [`crate::spec::edit`], and applying them belongs to the application:
//! a surface that mutated the system directly would put a second author in
//! the model and undo would stop being one thing.

use crate::ui::{theme::Ink, Intent};
use egui::text::{LayoutJob, TextFormat};
use egui::{FontFamily, FontId};

#[derive(Clone, Debug, PartialEq)]
pub enum Voice {
    /// What the person said.
    Person,
    /// What the agent said, in prose.
    Agent,
    /// What the agent DID, reported by the model rather than claimed by
    /// the agent — an edit that was refused says so here, so a turn cannot
    /// narrate a change it did not make.
    Edit,
    /// Something the host wants understood.
    Host,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub voice: Voice,
    pub text: String,
}

#[derive(Default)]
pub struct Chat {
    pub lines: Vec<Line>,

    pub draft: String,
    /// True while a turn is in flight, so the box can say so.
    pub thinking: bool,
    /// Latest host progress summary while the model is working.
    pub activity: Option<String>,
    /// Whether the conversation has the wide reading layout.
    pub expanded: bool,
    /// A turn finished and its answer has not been looked at. The panel this
    /// conversation lives in wears a purple dot until it is shown — a tab
    /// that finished answering while the person was elsewhere.
    pub wants_attention: bool,
}

impl Chat {
    pub fn say(&mut self, voice: Voice, text: impl Into<String>) {
        self.lines.push(Line {
            voice,
            text: text.into(),
        });
    }

    pub fn activity(&mut self, text: impl Into<String>) {
        self.activity = Some(text.into());
    }

    pub fn show(&mut self, ui: &mut egui::Ui, ink: Ink) -> Vec<Intent> {
        let mut intents = Vec::new();

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("CHAT")
                    .font(crate::ui::theme::weighted(
                        ui.ctx(),
                        crate::ui::theme::semibold(10.5),
                    ))
                    .extra_letter_spacing(0.6)
                    .color(ink.faint),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(if self.expanded { "collapse" } else { "expand" })
                    .on_hover_text("widen the conversation pane")
                    .clicked()
                {
                    self.expanded = !self.expanded;
                }
            });
        });
        ui.separator();

        egui::TopBottomPanel::bottom(ui.make_persistent_id("ask"))
            .resizable(true)
            .min_height(58.0)
            .frame(egui::Frame::none().inner_margin(egui::Margin::same(6.0)))
            .show_inside(ui, |ui| {
                if self.thinking {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(
                                self.activity.as_deref().unwrap_or("Kaos is working…"),
                            )
                            .size(12.0)
                            .color(ink.gold),
                        );
                        if ui.small_button("interrupt").clicked() {
                            intents.push(Intent::Interrupt);
                        }
                    });
                }
                let hint = if self.thinking {
                    "working…"
                } else {
                    "say what you want built"
                };
                let field = ui.add(
                    egui::TextEdit::multiline(&mut self.draft)
                        .desired_rows(2)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
                let send = ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                if field.has_focus() && send && !self.draft.trim().is_empty() {
                    let said = self.draft.trim().to_string();
                    self.draft.clear();
                    intents.push(Intent::Ask(said));
                }
            });

        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.lines.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(
                            "Ask for what you want and the floor is built as you talk.\n\n\
                             Try: review a diff, and only pay for a second opinion when the \
                             first one looks doubtful.",
                        )
                        .size(12.5)
                        .color(ink.faint),
                    );
                    return;
                }
                for (index, line) in self.lines.iter().enumerate() {
                    ui.add_space(10.0);
                    match line.voice {
                        Voice::Person => person_message(ui, &line.text, ink, index),
                        Voice::Agent => reply_message(ui, &line.text, ink, index),
                        Voice::Edit => {
                            notice_message(ui, "CHANGE", &line.text, ink.gold, ink, index)
                        }
                        Voice::Host => notice_message(ui, "KAOS", &line.text, ink.dim, ink, index),
                    }
                }
            });
        intents
    }
}

/// The Home Abraxas conversation grammar, repeated here because the System
/// Studio is also a standalone crate: a person's request is a compact note on
/// the right and the model's answer is a full-width reading page.
fn person_message(ui: &mut egui::Ui, text: &str, ink: Ink, index: usize) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        let width = (ui.available_width() * 0.78).max(200.0);
        egui::Frame::none()
            .fill(ink.info_dim)
            .rounding(12.0)
            .inner_margin(egui::Margin::symmetric(14.0, 9.0))
            .show(ui, |ui| {
                ui.set_max_width(width);
                markdown(ui, text, ink.ink, 14.0, false, ink, index);
            });
    });
}

fn reply_message(ui: &mut egui::Ui, text: &str, ink: Ink, index: usize) {
    ui.label(
        egui::RichText::new("SYSTEM")
            .font(crate::ui::theme::weighted(
                ui.ctx(),
                crate::ui::theme::semibold(12.0),
            ))
            .color(ink.gold),
    );
    ui.add_space(2.0);
    markdown(ui, text, ink.ink, 14.0, false, ink, index);
}

fn notice_message(
    ui: &mut egui::Ui,
    label: &str,
    text: &str,
    tone: egui::Color32,
    ink: Ink,
    index: usize,
) {
    egui::Frame::none()
        .stroke(egui::Stroke::new(1.0, ink.rule))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(label)
                    .font(crate::ui::theme::weighted(
                        ui.ctx(),
                        crate::ui::theme::semibold(11.5),
                    ))
                    .color(tone),
            );
            markdown(ui, text, ink.ink, 13.5, false, ink, index);
        });
}

/// Render the small, useful subset of Markdown model replies tend to use.
/// Terminal escapes are removed at this boundary, code fences get a stable
/// monospace block, tables get an aligned grid, and inline emphasis is
/// styled instead of shown as raw punctuation.
#[allow(clippy::too_many_arguments)]
fn markdown(
    ui: &mut egui::Ui,
    text: &str,
    color: egui::Color32,
    size: f32,
    strong: bool,
    ink: Ink,
    msg_index: usize,
) {
    let source = if text.contains('\u{1e}') || text.contains('\u{1f}') {
        kaos_core::chat::extract_chat_reply(text)
    } else {
        text.to_string()
    };
    let clean = visible_chat(&kaos_core::chat::clean_chat_reply(&source));
    let lines: Vec<&str> = clean.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let raw = lines[index];
        let line = raw.trim_end();
        if let Some(language) = line.trim_start().strip_prefix("```") {
            let start = index;
            index += 1;
            let body_start = index;
            while index < lines.len() && !lines[index].trim_start().starts_with("```") {
                index += 1;
            }
            let body = lines[body_start..index].join("\n");
            index += usize::from(index < lines.len());
            code_block(ui, language.trim(), &body, ink, msg_index, start);
            continue;
        }
        if line.contains('|')
            && lines
                .get(index + 1)
                .is_some_and(|next| is_table_separator(next))
        {
            let start = index;
            index += 2;
            while index < lines.len()
                && lines[index].contains('|')
                && !lines[index].trim().is_empty()
            {
                index += 1;
            }
            table(ui, &lines[start..index], color, size, ink, msg_index, start);
            continue;
        }
        if line.trim().is_empty() {
            ui.add_space(3.0);
            index += 1;
            continue;
        }
        if matches!(line.trim(), "---" | "***" | "___") {
            ui.add_space(2.0);
            ui.separator();
            ui.add_space(2.0);
            index += 1;
            continue;
        }
        let mut prefix = String::new();
        let mut body = line;
        let heading_level = line.bytes().take_while(|byte| *byte == b'#').count();
        let heading =
            (1..=4).contains(&heading_level) && line.as_bytes().get(heading_level) == Some(&b' ');
        if heading {
            body = line[heading_level + 1..].trim();
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            if let Some(rest) = rest
                .strip_prefix("[x] ")
                .or_else(|| rest.strip_prefix("[X] "))
            {
                prefix.push_str("☑ ");
                body = rest;
            } else if let Some(rest) = rest.strip_prefix("[ ] ") {
                prefix.push_str("☐ ");
                body = rest;
            } else {
                prefix.push_str("• ");
                body = rest;
            }
        } else if let Some(rest) = line.strip_prefix("> ") {
            prefix.push_str("│ ");
            body = rest;
        } else if let Some(at) = line
            .find(". ")
            .filter(|at| *at > 0 && line[..*at].bytes().all(|b| b.is_ascii_digit()))
        {
            prefix.push_str(&line[..at + 2]);
            body = &line[at + 2..];
        }
        let mut job = LayoutJob::default();
        job.wrap.max_width = ui.available_width();
        let heading_size = match heading_level {
            1 => 20.0,
            2 => 17.0,
            3 => 14.5,
            _ => 13.0,
        };
        append_spans(
            &mut job,
            &format!("{prefix}{body}"),
            if heading {
                FontFamily::Name(crate::ui::theme::SEMIBOLD.into())
            } else {
                FontFamily::Proportional
            },
            if heading { heading_size } else { size },
            color,
            strong || heading,
            ink,
            false,
        );
        if heading {
            ui.add_space(if heading_level <= 2 { 6.0 } else { 3.0 });
        }
        ui.label(job);
        if heading_level == 1 {
            ui.separator();
        }
        index += 1;
    }
}

fn code_block(
    ui: &mut egui::Ui,
    language: &str,
    body: &str,
    ink: Ink,
    msg_index: usize,
    start: usize,
) {
    egui::Frame::none()
        .fill(ink.sunk)
        .stroke(egui::Stroke::new(1.0, ink.rule))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !language.is_empty() {
                ui.label(
                    egui::RichText::new(language.to_uppercase())
                        .font(crate::ui::theme::weighted(
                            ui.ctx(),
                            crate::ui::theme::medium(10.5),
                        ))
                        .color(ink.faint),
                );
            }
            egui::ScrollArea::horizontal()
                .id_salt(("system-chat-code", msg_index, start))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(body)
                                .monospace()
                                .size(12.5)
                                .color(ink.ink),
                        )
                        .extend(),
                    );
                });
        });
}

/// True when `line` is a table header/body separator, e.g. `| :--- | ---: |`.
fn is_table_separator(line: &str) -> bool {
    let cells: Vec<_> = line
        .trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect();
    cells.len() > 1
        && !cells.is_empty()
        && cells.iter().all(|cell| {
            let dashes = cell.trim_matches(':');
            dashes.len() >= 3 && dashes.chars().all(|c| c == '-')
        })
}

/// Render a run of pipe-delimited lines (header, separator, body rows) as an
/// aligned grid instead of raw text with literal `|` characters — the
/// previous line-by-line renderer had no notion of a table at all, so a
/// model's table came out as unaligned proportional-font text with a row of
/// bare dashes where the header separator belongs.
#[allow(clippy::too_many_arguments)]
fn table(
    ui: &mut egui::Ui,
    rows: &[&str],
    color: egui::Color32,
    size: f32,
    ink: Ink,
    msg_index: usize,
    start: usize,
) {
    egui::ScrollArea::horizontal()
        .id_salt(("chat-table-scroll", msg_index, start))
        .show(ui, |ui| {
            egui::Grid::new(ui.make_persistent_id(("chat-table", msg_index, start)))
                .striped(true)
                .spacing(egui::vec2(14.0, 6.0))
                .show(ui, |ui| {
                    for (row, line) in rows.iter().enumerate().filter(|(row, _)| *row != 1) {
                        for cell in line.trim().trim_matches('|').split('|') {
                            let mut job = LayoutJob::default();
                            append_spans(
                                &mut job,
                                cell.trim(),
                                FontFamily::Proportional,
                                size,
                                color,
                                row == 0,
                                ink,
                                false,
                            );
                            ui.label(job);
                        }
                        ui.end_row();
                    }
                });
        });
    ui.add_space(4.0);
}

fn visible_chat(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t' | '\r'))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn append_spans(
    job: &mut LayoutJob,
    text: &str,
    family: FontFamily,
    size: f32,
    color: egui::Color32,
    strong: bool,
    ink: Ink,
    code_block: bool,
) {
    let normal = TextFormat {
        font_id: FontId::new(
            size,
            if strong && family == FontFamily::Proportional {
                FontFamily::Name(crate::ui::theme::MEDIUM.into())
            } else {
                family.clone()
            },
        ),
        color,
        background: if code_block {
            ink.sunk
        } else {
            egui::Color32::TRANSPARENT
        },
        extra_letter_spacing: if strong { 0.15 } else { 0.0 },
        ..Default::default()
    };
    let code = TextFormat {
        font_id: FontId::monospace(size),
        color: ink.gold,
        background: ink.sunk,
        ..Default::default()
    };
    let bold = TextFormat {
        font_id: crate::ui::theme::semibold(size),
        color: ink.ink,
        ..normal.clone()
    };
    let mut rest = text;
    while let Some(start) = rest.find("`") {
        if start > 0 {
            append_emphasis(job, &rest[..start], &normal, &bold);
        }
        let after = &rest[start + 1..];
        let Some(end) = after.find("`") else {
            job.append("`", 0.0, normal.clone());
            rest = after;
            continue;
        };
        job.append(&after[..end], 0.0, code.clone());
        rest = &after[end + 1..];
    }
    append_emphasis(job, rest, &normal, &bold);
}

fn append_emphasis(job: &mut LayoutJob, text: &str, normal: &TextFormat, bold: &TextFormat) {
    let mut rest = text;
    while let Some(start) = rest.find("**") {
        if start > 0 {
            job.append(&rest[..start], 0.0, normal.clone());
        }
        let after = &rest[start + 2..];
        let Some(end) = after.find("**") else {
            job.append("**", 0.0, normal.clone());
            rest = after;
            continue;
        };
        job.append(&after[..end], 0.0, bold.clone());
        rest = &after[end + 2..];
    }
    job.append(rest, 0.0, normal.clone());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_separator_is_recognized_and_data_rows_are_not() {
        assert!(is_table_separator("| :--- | ---: |"));
        assert!(is_table_separator("|---|---|"));
        assert!(!is_table_separator("| value | text |"));
        assert!(!is_table_separator("not a table row"));
    }

    #[test]
    fn chat_text_drops_nonprinting_controls() {
        assert_eq!(visible_chat("ready\u{1e}work"), "readywork");
        assert_eq!(
            kaos_core::chat::extract_chat_reply(
                "\u{1e}FOLD_OPEN\u{1f}work\n\u{1e}FOLD_SAY\u{1f}reading\n\u{1e}FOLD_CLOSE\nchat final answer\nanswer"
            ),
            "answer"
        );
        assert_eq!(
            kaos_core::chat::clean_chat_reply("\u{1b}[31manswer\u{1b}[0m"),
            "answer"
        );
    }
}
