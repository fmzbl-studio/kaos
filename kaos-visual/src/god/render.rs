//! Readable replies and execution logs, with raw bytes still available.
use super::*;

/// Keep history rendering bounded even when a permanent agent has thousands
/// of turns. Pages count back from the latest entries; no history is discarded.
pub(super) fn history_range(
    ui: &mut egui::Ui,
    len: usize,
    size: usize,
    salt: impl std::hash::Hash,
) -> std::ops::Range<usize> {
    let id = ui.make_persistent_id(("history-page", salt));
    let last = len.saturating_sub(1) / size;
    let mut page = ui
        .data_mut(|d| d.get_temp::<usize>(id).unwrap_or(0))
        .min(last);
    if last > 0 {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(page < last, egui::Button::new("Earlier"))
                .clicked()
            {
                page += 1;
            }
            if ui
                .add_enabled(page > 0, egui::Button::new("Newer"))
                .clicked()
            {
                page -= 1;
            }
            if ui
                .add_enabled(page > 0, egui::Button::new("Latest"))
                .clicked()
            {
                page = 0;
            }
            let end = len.saturating_sub(page * size);
            ui.small(format!("{}–{end} of {len}", end.saturating_sub(size) + 1));
        });
    }
    ui.data_mut(|d| d.insert_temp(id, page));
    let end = len.saturating_sub(page * size);
    end.saturating_sub(size)..end
}

#[derive(Debug, PartialEq)]
enum Span {
    Text(String),
    Strong(String),
    Emphasis(String),
    Code(String),
    Link(String, String),
}

fn spans(mut input: &str) -> Vec<Span> {
    let mut result = Vec::new();
    let mut plain = String::new();
    while !input.is_empty() {
        if let Some(rest) = input.strip_prefix('\\') {
            if let Some(c) = rest.chars().next() {
                plain.push(c);
                input = &rest[c.len_utf8()..];
                continue;
            }
        }
        let mut found = None;
        for (marker, kind) in [("**", 0), ("__", 0), ("`", 1), ("*", 2)] {
            if let Some(rest) = input.strip_prefix(marker) {
                if let Some(end) = rest.find(marker).filter(|n| *n > 0) {
                    let content = rest[..end].to_string();
                    found = Some((
                        match kind {
                            0 => Span::Strong(content),
                            1 => Span::Code(content),
                            _ => Span::Emphasis(content),
                        },
                        marker.len() * 2 + end,
                    ));
                    break;
                }
            }
        }
        if found.is_none() && input.starts_with('[') {
            if let Some(middle) = input.find("](") {
                let suffix = &input[middle + 2..];
                if let Some(end) = suffix.find(')') {
                    let url = &suffix[..end];
                    if url.starts_with("https://")
                        || url.starts_with("http://")
                        || url.starts_with("mailto:")
                    {
                        found = Some((
                            Span::Link(input[1..middle].into(), url.into()),
                            middle + end + 3,
                        ));
                    }
                }
            }
        }
        if let Some((span, bytes)) = found {
            if !plain.is_empty() {
                result.push(Span::Text(std::mem::take(&mut plain)));
            }
            result.push(span);
            input = &input[bytes..];
        } else {
            let c = input.chars().next().unwrap();
            plain.push(c);
            input = &input[c.len_utf8()..];
        }
    }
    if !plain.is_empty() {
        result.push(Span::Text(plain));
    }
    result
}

pub(crate) fn inline(ui: &mut egui::Ui, text: &str, ink: Ink, size: f32) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for span in spans(text) {
            let rich = match span {
                Span::Text(text) => egui::RichText::new(text).size(size).color(ink.ink),
                Span::Strong(text) => egui::RichText::new(text)
                    .size(size + 0.5)
                    .strong()
                    .color(ink.accent),
                Span::Emphasis(text) => egui::RichText::new(text)
                    .size(size)
                    .italics()
                    .color(ink.ink),
                Span::Code(text) => egui::RichText::new(text)
                    .monospace()
                    .size(size - 1.0)
                    .color(ink.secondary)
                    .background_color(crate::role_wash(ink.secondary, 15)),
                Span::Link(label, url) => {
                    ui.hyperlink_to(label, url);
                    continue;
                }
            };
            ui.add(egui::Label::new(rich).wrap());
        }
    });
}

fn table_separator(line: &str) -> bool {
    let cells: Vec<_> = line
        .trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect();
    cells.len() > 1
        && cells.iter().all(|cell| {
            let dashes = cell.trim_matches(':');
            dashes.len() >= 3 && dashes.chars().all(|c| c == '-')
        })
}

fn prose(ui: &mut egui::Ui, text: &str, ink: Ink) {
    let lines: Vec<_> = text.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index].trim();
        if index + 1 < lines.len() && line.contains('|') && table_separator(lines[index + 1]) {
            let start = index;
            index += 2;
            while index < lines.len()
                && lines[index].contains('|')
                && !lines[index].trim().is_empty()
            {
                index += 1;
            }
            egui::ScrollArea::horizontal()
                .id_salt(("god-table", start))
                .show(ui, |ui| {
                    egui::Grid::new(ui.make_persistent_id(("table", start)))
                        .striped(true)
                        .spacing(egui::vec2(16.0, 7.0))
                        .show(ui, |ui| {
                            for (row, line) in lines[start..index]
                                .iter()
                                .enumerate()
                                .filter(|(row, _)| *row != 1)
                            {
                                for cell in line.trim().trim_matches('|').split('|') {
                                    if row == 0 {
                                        ui.strong(cell.trim());
                                    } else {
                                        inline(ui, cell.trim(), ink, 14.0);
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
            ui.add_space(5.0);
            continue;
        }
        index += 1;
        if line.is_empty() {
            ui.add_space(6.0);
            continue;
        }
        if matches!(line, "---" | "***" | "___") {
            ui.separator();
            continue;
        }
        let heading = line.bytes().take_while(|c| *c == b'#').count();
        if (1..=6).contains(&heading) && line.as_bytes().get(heading) == Some(&b' ') {
            ui.add_space(6.0);
            inline(
                ui,
                line[heading..].trim(),
                ink,
                (22.0 - heading as f32 * 1.5).max(15.0),
            );
            continue;
        }
        let bullet = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("+ "));
        let number = line
            .find(". ")
            .filter(|end| *end > 0 && line[..*end].bytes().all(|c| c.is_ascii_digit()));
        if let Some(item) = bullet {
            ui.horizontal_top(|ui| {
                ui.colored_label(ink.secondary, "•");
                inline(ui, item, ink, 14.0);
            });
        } else if let Some(end) = number {
            ui.horizontal_top(|ui| {
                ui.colored_label(ink.secondary, &line[..end + 1]);
                inline(ui, &line[end + 2..], ink, 14.0);
            });
        } else if let Some(quote) = line.strip_prefix("> ") {
            ui.horizontal_top(|ui| {
                ui.colored_label(ink.secondary, "│");
                inline(ui, quote, ink, 14.0);
            });
        } else {
            inline(ui, line, ink, 14.0);
        }
    }
}

pub(crate) fn text(ui: &mut egui::Ui, text: &str, ink: Ink) {
    text_as(ui, text, ink, crate::prose::pretty());
}

/// A person's side of any conversation.
///
/// Home established the useful visual grammar for chat: requests are compact,
/// right-aligned notes while answers are full-width reading pages.  Keeping
/// this at the rendering boundary prevents every workspace from inventing a
/// different kind of speech bubble.
pub(crate) fn person_message(ui: &mut egui::Ui, body: &str, ink: Ink, meta: &str) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        let width = (ui.available_width() * 0.78).max(200.0);
        egui::Frame::none()
            .fill(ink.wash(crate::theme::State::Info))
            .rounding(12.0)
            .inner_margin(egui::Margin::symmetric(14.0, 9.0))
            .show(ui, |ui| {
                // The frame has already reserved its padding. A narrow dock
                // can leave less room than the preferred bubble width.
                ui.set_max_width(width.min(ui.available_width()));
                // Right-to-left places the bubble, but its paragraphs belong
                // below one another rather than marching out of the panel.
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.label(egui::RichText::new(meta).size(11.0).color(ink.faint));
                    text(ui, body, ink);
                });
            });
    });
}

/// An assistant, God, or agent's side of any conversation: optional quiet
/// attribution followed by the same document renderer used by Home Abraxas.
pub(crate) fn reply_message(
    ui: &mut egui::Ui,
    body: &str,
    ink: Ink,
    speaker: Option<(&str, egui::Color32)>,
    meta: Option<&str>,
) {
    if speaker.is_some() || meta.is_some_and(|value| !value.is_empty()) {
        ui.horizontal_wrapped(|ui| {
            if let Some((speaker, tone)) = speaker {
                ui.label(
                    egui::RichText::new(speaker)
                        .font(kaos_system::ui::theme::semibold(12.0))
                        .color(tone),
                );
            }
            if let Some(meta) = meta.filter(|value| !value.is_empty()) {
                ui.label(egui::RichText::new(meta).size(11.0).color(ink.faint));
            }
        });
        ui.add_space(2.0);
    }
    text(ui, body, ink);
}

/// [`text`], in the mode given rather than the app's.
pub(crate) fn text_as(ui: &mut egui::Ui, text: &str, ink: Ink, pretty: bool) {
    let text = kaos_core::chat::strip_terminal_escapes(text);
    ui.scope(|ui| {
        // Dock chrome can inherit truncation. Conversation content, including
        // hyperlinks and table cells, must wrap to the actual pane width.
        ui.set_max_width(ui.available_width());
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.spacing_mut().item_spacing.y = 4.0;
        // Every chat comes through here, so this is where pretty mode is.
        if pretty {
            crate::prose::show(ui, ink, &text);
            return;
        }
        for (index, block) in crate::chat_blocks(&text).into_iter().enumerate() {
            ui.push_id(index, |ui| match block {
                crate::ChatBlock::Prose(text) => prose(ui, &text, ink),
                crate::ChatBlock::Code { language, text } => {
                    if !language.is_empty() {
                        ui.small(language.to_uppercase());
                    }
                    if language.eq_ignore_ascii_case("rebis") {
                        crate::paint_rebis_panel(ui, &text, ink);
                    } else {
                        crate::paint_code_panel(ui, &text, ink, ink.secondary);
                    }
                }
            });
        }
    });
}

pub(super) fn trace(ui: &mut egui::Ui, text: &str, ink: Ink, salt: &str) {
    let range = history_range(ui, text.lines().count(), 400, salt);
    let lines = text
        .lines()
        .skip(range.start)
        .take(range.len())
        .map(str::to_string)
        .collect::<Vec<_>>();
    stream_page(ui, &lines, ink, salt);
}

pub(crate) fn stream(ui: &mut egui::Ui, lines: &[String], ink: Ink, salt: &str) {
    let range = history_range(ui, lines.len(), 400, salt);
    stream_page(ui, &lines[range], ink, salt);
}

fn stream_page(ui: &mut egui::Ui, lines: &[String], ink: Ink, salt: &str) {
    if crate::showing_raw() {
        crate::paint_code_panel(ui, &lines.join("\n"), ink, ink.faint);
        return;
    }
    let lines: Vec<_> = lines
        .iter()
        .map(|line| {
            let line = line.strip_prefix("chat    ").unwrap_or(line);
            crate::plain_english(line).unwrap_or_else(|| line.to_string())
        })
        .collect();
    sections(ui, &formatted_sections(&lines), ink, salt);
}

// The shared trace parser folds long stretches of bare lines for the console.
// Expand those synthetic folds here so they cannot split a Markdown code block.
fn formatted_sections(lines: &[String]) -> Vec<crate::StreamSection> {
    fn expand(items: Vec<crate::StreamSection>) -> Vec<crate::StreamSection> {
        items
            .into_iter()
            .flat_map(|item| match item {
                crate::StreamSection::Fold { title, body } if title == "⋯ earlier output" => {
                    expand(body)
                }
                crate::StreamSection::Fold { title, body } => vec![crate::StreamSection::Fold {
                    title,
                    body: expand(body),
                }],
                other => vec![other],
            })
            .collect()
    }
    expand(crate::stream_sections(lines))
}

fn sections(ui: &mut egui::Ui, items: &[crate::StreamSection], ink: Ink, salt: &str) {
    let mut paragraph = Vec::new();
    let mut in_code = false;
    fn flush(ui: &mut egui::Ui, lines: &mut Vec<String>, ink: Ink) {
        if !lines.is_empty() {
            text(ui, &lines.join("\n"), ink);
            lines.clear();
        }
    }
    for (index, item) in items.iter().enumerate() {
        match item {
            crate::StreamSection::Line(line) => {
                if in_code {
                    paragraph.push(line.clone());
                    if line.trim_start().starts_with("```") {
                        in_code = false;
                    }
                    continue;
                }
                let parsed = crate::stream_line(line);
                if parsed.body.trim_start().starts_with("```") {
                    in_code = true;
                }
                if matches!(
                    parsed.tag,
                    None | Some("answer" | "reply" | "result" | "say")
                ) {
                    paragraph.push(parsed.body.to_string());
                } else {
                    flush(ui, &mut paragraph, ink);
                    crate::paint_stream_line(ui, line, ink);
                }
            }
            crate::StreamSection::Fold { title, body } => {
                flush(ui, &mut paragraph, ink);
                ui.push_id((salt, index), |ui| {
                    if kaos_core::chaos::is_composed_section(title) {
                        let source =
                            kaos_core::chaos::composed_source(&crate::stream_section_text(body));
                        egui::CollapsingHeader::new(title)
                            .default_open(false)
                            .show(ui, |ui| crate::paint_rebis_source(ui, &source, ink));
                    } else {
                        ui.collapsing(title, |ui| sections(ui, body, ink, salt));
                    }
                });
            }
        }
    }
    flush(ui, &mut paragraph, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_chat_wraps_every_span_inside_the_viewport() {
        let ctx = crate::test_context();
        let message = format!("- **Status with a long heading:** {} **last words**\n> {}\n{}\n[{}](https://example.test)",
            "long answer with unicode 四 and details ".repeat(12),
            "a quoted explanation ".repeat(8), "very_long_path_without_spaces/".repeat(8),
            "long linked explanation ".repeat(8));
        for width in [180.0, 260.0, 420.0] {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 4000.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        // A containing dock may choose truncation for its chrome.
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        egui::ScrollArea::vertical().show(ui, |ui| text(ui, &message, Ink::load()));
                    });
                },
            );
            let mut found_end = false;
            for shape in output.shapes {
                if let egui::Shape::Text(t) = shape.shape {
                    found_end |= t.galley.text().contains("last words");
                    assert!(
                        !t.galley.elided,
                        "text elided at {width}: {}",
                        t.galley.text()
                    );
                    for row in &t.galley.rows {
                        let bounds = row.rect.translate(t.pos.to_vec2());
                        assert!(
                            bounds.right() <= shape.clip_rect.right() + 1.0,
                            "text crosses chat edge at {width}: {bounds:?} clip {:?}: {}",
                            shape.clip_rect,
                            t.galley.text()
                        );
                    }
                }
            }
            assert!(found_end, "the final answer text must be painted");
        }
    }
    #[test]
    fn output_renders_markdown_and_preserves_protocol_words_inside_code() {
        let ctx = crate::test_context();
        let mut lines = "## Result\n**Success** from *worker* with `a_b`.\n\n| Agent | Result |\n| --- | --- |\n| worker | complete |\n\n```text\nanswer raw code\n```".lines().map(str::to_string).collect::<Vec<_>>();
        lines.push("```text".into());
        lines.extend((0..30).map(|n| format!("result literal {n}")));
        lines.push("```".into());
        for width in [1280.0, 600.0] {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 820.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        sections(
                            ui,
                            &formatted_sections(&lines),
                            Ink::load(),
                            "formatted-test",
                        )
                    });
                },
            );
            let text = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            assert!(text.contains("Success"), "{text}");
            assert!(text.contains("a_b"), "{text}");
            assert!(text.contains("answer raw code"), "{text}");
            assert!(text.contains("result literal 0"), "{text}");
            assert!(text.contains("result literal 29"), "{text}");
            assert!(!text.contains("**Success**"), "{text}");
            assert!(!text.contains("| --- |"), "{text}");
        }
    }

    #[test]
    fn inline_formatting_keeps_unicode_code_and_links() {
        assert_eq!(
            spans("**résultat 四** and `a_b` *done* [details](https://example.test/x)"),
            vec![
                Span::Strong("résultat 四".into()),
                Span::Text(" and ".into()),
                Span::Code("a_b".into()),
                Span::Text(" ".into()),
                Span::Emphasis("done".into()),
                Span::Text(" ".into()),
                Span::Link("details".into(), "https://example.test/x".into()),
            ]
        );
        assert_eq!(
            spans("unfinished **mark"),
            vec![Span::Text("unfinished **mark".into())]
        );
        assert!(table_separator("| :--- | ---: |"));
        assert!(!table_separator("| value | text |"));
    }
}
