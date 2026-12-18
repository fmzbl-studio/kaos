//! The current Kaos configuration, grouped for a studio rather than copied.

use crate::settings::{active_config_docs, active_config_keys, Kind, Settings};
use crate::ui::theme::Ink;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Studio,
    Harness,
    Models,
    Agents,
    Tools,
    Runtime,
    Diagnostics,
}

impl Group {
    const ALL: [Group; 7] = [
        Group::Studio,
        Group::Harness,
        Group::Models,
        Group::Agents,
        Group::Tools,
        Group::Runtime,
        Group::Diagnostics,
    ];

    fn label(self) -> &'static str {
        match self {
            Group::Studio => "Studio",
            Group::Harness => "Harness",
            Group::Models => "Models & providers",
            Group::Agents => "Agent runtime",
            Group::Tools => "Tools & authority",
            Group::Runtime => "Rebis runtime",
            Group::Diagnostics => "Diagnostics",
        }
    }
}

fn group(key: &str) -> Group {
    match key {
        "theme" | "vim_mode" => Group::Studio,
        key if key.starts_with("KAOS_CHAOS") || key.starts_with("KAOS_AUTO") => Group::Harness,
        "KAOS_MODEL"
        | "KAOS_THINK"
        | "KAOS_TIMEOUT_S"
        | "KAOS_CHAT_TIMEOUT_S"
        | "KAOS_ABRAXAS_TIMEOUT_S"
        | "KAOS_ABRAXAS_STEPS"
        | "KAOS_ABRAXAS_WORK_TIMEOUT_S"
        | "KAOS_ABRAXAS_ATTEMPTS"
        | "KAOS_MAX_RETRIES"
        | "KAOS_MAX_TOKENS"
        | "KAOS_NUM_PREDICT"
        | "KAOS_NUM_CTX"
        | "KAOS_OLLAMA_KEEP_ALIVE"
        | "KAOS_FABLE_FALLBACK_MODEL"
        | "KAOS_PROVIDER_SORT"
        | "KAOS_PROVIDER_ONLY"
        | "KAOS_ROUTE_ALLOW"
        | "OPENAI_BASE_URL"
        | "OPENROUTER_BASE_URL"
        | "OLLAMA_HOST" => Group::Models,
        "KAOS_MAX_STEPS" | "KAOS_MAX_AGENT_STEPS" => Group::Agents,
        "KAOS_HAND"
        | "KAOS_PROTECT"
        | "KAOS_NO_FORGE"
        | "KAOS_NO_DREAM"
        | "KAOS_NO_PARADIGM"
        | "KAOS_ALLOW_TOOLS"
        | "KAOS_BASH_TIMEOUT_S"
        | "KAOS_MAX_BASH_TIMEOUT_S"
        | "KAOS_LOAD_ROOTS"
        | "KAOS_LOAD_ANYWHERE"
        | "KAOS_ALLOW_SUDO"
        | "KAOS_GATE"
        | "KAOS_GATE_TIMEOUT_S"
        | "KAOS_QUIET"
        | "KAOS_SEARCH"
        | "KAOS_SEARCH_RESULTS"
        | "KAOS_SEARCH_SNIPPETS"
        | "KAOS_SEARCH_SNIPPET_CHARS" => Group::Tools,
        "KAOS_DEBUG" => Group::Diagnostics,
        _ => Group::Runtime,
    }
}

fn matches(doc: &kaos_core::config::ConfigDoc, query: &str) -> bool {
    let query = query.trim().to_ascii_lowercase();
    query.is_empty()
        || doc.key.to_ascii_lowercase().contains(&query)
        || doc.summary.to_ascii_lowercase().contains(&query)
        || doc.details.to_ascii_lowercase().contains(&query)
}

/// Draw settings. Returns true when the palette changed and should be applied
/// immediately by the application.
pub fn show(ui: &mut egui::Ui, settings: &mut Settings, ink: Ink) -> bool {
    let drafts_id = ui.make_persistent_id("settings-drafts");
    let mut drafts = ui.data(|data| {
        data.get_temp::<BTreeMap<String, String>>(drafts_id)
            .unwrap_or_default()
    });
    if !settings.complaints().is_empty() {
        for note in settings.complaints() {
            ui.label(egui::RichText::new(note).size(12.0).color(ink.gold));
        }
        ui.separator();
    }

    let search_id = ui.id().with("settings-search");
    let mut query = ui
        .ctx()
        .data_mut(|data| data.get_temp::<String>(search_id).unwrap_or_default());
    ui.add(
        egui::TextEdit::singleline(&mut query)
            .hint_text("find any Kaos setting")
            .desired_width(f32::INFINITY),
    );
    ui.ctx()
        .data_mut(|data| data.insert_temp(search_id, query.clone()));
    ui.label(
        egui::RichText::new(format!(
            "{} current controls · Kaos's active harness · legacy conclave/myth keys hidden",
            active_config_keys().count()
        ))
        .size(11.0)
        .color(ink.faint),
    );

    let mut notice = None;
    ui.horizontal(|ui| {
        if ui.small_button("reload").clicked() {
            settings.reload();
            drafts.clear();
            notice = Some("reloaded Kaos configuration".to_string());
        }
        if ui.small_button("restore documented defaults").clicked() {
            notice = Some(match settings.restore_defaults() {
                Ok(()) => {
                    drafts.clear();
                    "restored Kaos defaults".to_string()
                }
                Err(error) => format!("could not restore defaults: {error}"),
            });
        }
    });
    if let Some(note) = notice {
        ui.label(egui::RichText::new(note).size(11.5).color(ink.gold));
    }

    let mut writes: Vec<(String, String)> = Vec::new();
    let model_choices = model_choices();
    for section in Group::ALL {
        let docs: Vec<_> = active_config_docs()
            .filter(|doc| group(doc.key) == section && matches(doc, &query))
            .collect();
        if docs.is_empty() {
            continue;
        }
        egui::CollapsingHeader::new(format!("{}  {}", section.label(), docs.len()))
            .default_open(matches!(section, Group::Harness | Group::Models))
            .show(ui, |ui| {
                for doc in docs {
                    setting_row(
                        ui,
                        settings,
                        doc,
                        ink,
                        &model_choices,
                        &mut writes,
                        &mut drafts,
                    );
                }
            });
    }

    let environment: Vec<_> = kaos_core::config::ENVIRONMENT_DOCS
        .iter()
        .filter(|doc| matches_environment(doc, &query))
        .collect();
    if !environment.is_empty() {
        egui::CollapsingHeader::new(format!("ENVIRONMENT · read-only  {}", environment.len()))
            .default_open(false)
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Environment variables are intentionally not written to the persistent file. Set them in the launching shell; this view shows the effective process value.",
                    )
                    .size(11.0)
                    .color(ink.faint),
                );
                for doc in environment {
                    ui.add_space(4.0);
                    let value = std::env::var(doc.key).unwrap_or_else(|_| "unset".to_string());
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(doc.key).monospace().size(11.5).color(ink.dim));
                        ui.label(egui::RichText::new(&value).size(11.5).color(ink.gold));
                    });
                    ui.label(egui::RichText::new(doc.details).size(11.0).color(ink.faint));
                    ui.label(
                        egui::RichText::new(format!("{} = {}", doc.key, value))
                            .monospace()
                            .size(10.5)
                            .color(ink.dim),
                    );
                }
            });
    }

    let mut theme_changed = false;
    for (key, value) in writes {
        match settings.set(&key, &value) {
            Ok(()) => {
                drafts.remove(&key);
                theme_changed |= key == "theme";
            }
            Err(why) => {
                ui.label(egui::RichText::new(why).size(12.0).color(ink.gold));
            }
        }
    }
    ui.data_mut(|data| data.insert_temp(drafts_id, drafts));
    theme_changed
}

fn matches_environment(doc: &kaos_core::config::EnvironmentDoc, query: &str) -> bool {
    let query = query.trim().to_ascii_lowercase();
    query.is_empty()
        || doc.key.to_ascii_lowercase().contains(&query)
        || doc.details.to_ascii_lowercase().contains(&query)
}

fn setting_row(
    ui: &mut egui::Ui,
    settings: &Settings,
    doc: &kaos_core::config::ConfigDoc,
    ink: Ink,
    model_choices: &[String],
    writes: &mut Vec<(String, String)>,
    drafts: &mut BTreeMap<String, String>,
) {
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(doc.key)
                .size(11.5)
                .monospace()
                .color(ink.dim),
        );
        if settings.overridden(doc.key) {
            ui.label(
                egui::RichText::new("env override")
                    .size(10.0)
                    .color(ink.gold),
            )
            .on_hover_text(format!("effective value: {}", settings.effective(doc.key)));
        }
    });
    ui.label(egui::RichText::new(doc.summary).size(12.0).color(ink.ink));
    let current = settings.get(doc.key).to_string();
    if is_model_binding(doc.key) {
        let value = drafts.entry(doc.key.to_string()).or_insert(current.clone());
        if completing_model(ui, doc.key, value, model_choices, ink.faint) {
            writes.push((doc.key.to_string(), value.clone()));
        }
    } else {
        match doc.kind {
            Kind::Boolean => {
                let mut enabled = matches!(
                    current.to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                );
                let label = if enabled { "on" } else { "off" };
                if ui.checkbox(&mut enabled, label).changed() {
                    writes.push((doc.key.to_string(), enabled.to_string()));
                }
            }
            Kind::TriState => {
                let selected = match current.to_ascii_lowercase().as_str() {
                    "1" | "true" | "yes" | "on" => "on",
                    "0" | "false" | "no" | "off" => "off",
                    _ => "inherit",
                };
                ui.horizontal(|ui| {
                    for (label, value) in [("inherit", ""), ("off", "false"), ("on", "true")] {
                        if ui.selectable_label(selected == label, label).clicked() {
                            writes.push((doc.key.to_string(), value.to_string()));
                        }
                    }
                });
            }
            Kind::Choice => {
                egui::ComboBox::from_id_salt(("config", doc.key))
                    .selected_text(if current.is_empty() {
                        "inherit"
                    } else {
                        &current
                    })
                    .show_ui(ui, |ui| {
                        for option in kaos_core::config::choices(doc.key) {
                            if ui.selectable_label(current == *option, *option).clicked() {
                                writes.push((doc.key.to_string(), (*option).to_string()));
                            }
                        }
                    });
            }
            _ => {
                let value = drafts.entry(doc.key.to_string()).or_insert(current.clone());
                let hint = kaos_core::config::default_value(doc.key)
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| doc.kind.label().to_string());
                let response = ui.add(
                    egui::TextEdit::singleline(value)
                        .id_source(("config-value", doc.key))
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
                if response.lost_focus() && *value != current {
                    writes.push((doc.key.to_string(), value.clone()));
                }
            }
        }
    }
    ui.label(egui::RichText::new(doc.details).size(11.0).color(ink.faint));
    ui.label(
        egui::RichText::new(doc.example)
            .size(10.5)
            .monospace()
            .color(ink.dim),
    );
    ui.separator();
}

fn is_model_binding(key: &str) -> bool {
    matches!(
        key,
        "KAOS_MODEL" | "KAOS_CHAOS_EXPERT" | "KAOS_CHAOS_FAST" | "KAOS_CHAOS_CHEAP"
    )
}

/// Kaos-style model completion: the field remains editable, while focus or
/// typing searches every word anywhere in the full selector. Custom bindings are
/// therefore still possible, but known providers are one click away.
fn completing_model(
    ui: &mut egui::Ui,
    key: &str,
    value: &mut String,
    choices: &[String],
    faint: egui::Color32,
) -> bool {
    let popup_id = ui.make_persistent_id(("model-completions", key));
    let highlight_id = ui.make_persistent_id(("model-highlight", key));
    let before = value.clone();
    let field = ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .hint_text("ollama:qwen3:4b or openrouter:vendor/model"),
    );
    let query = value.to_ascii_lowercase();
    let matches: Vec<&String> = choices
        .iter()
        .filter(|choice| {
            let choice = choice.to_ascii_lowercase();
            query.split_whitespace().all(|word| choice.contains(word))
        })
        .collect();
    if field.gained_focus() || field.changed() {
        ui.memory_mut(|memory| memory.open_popup(popup_id));
        ui.data_mut(|data| data.insert_temp(highlight_id, 0usize));
    }
    let mut highlight = ui
        .data(|data| data.get_temp::<usize>(highlight_id))
        .unwrap_or(0)
        .min(matches.len().saturating_sub(1));
    let mut accepted = None;
    if ui.memory(|memory| memory.is_popup_open(popup_id)) {
        let (down, up, accept, dismiss) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Tab),
                input.key_pressed(egui::Key::Escape),
            )
        });
        if !matches.is_empty() {
            if down {
                highlight = (highlight + 1).min(matches.len() - 1);
            }
            if up {
                highlight = highlight.saturating_sub(1);
            }
            if accept {
                accepted = Some(matches[highlight].clone());
            }
        }
        if dismiss {
            ui.memory_mut(|memory| memory.close_popup());
        }
        ui.data_mut(|data| data.insert_temp(highlight_id, highlight));
        let side = if field.rect.bottom() + 210.0 > ui.ctx().screen_rect().bottom() {
            egui::AboveOrBelow::Above
        } else {
            egui::AboveOrBelow::Below
        };
        egui::popup::popup_above_or_below_widget(
            ui,
            popup_id,
            &field,
            side,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(field.rect.width().max(260.0));
                if matches.is_empty() {
                    ui.colored_label(faint, "no matching models");
                } else {
                    for (index, choice) in matches.iter().enumerate() {
                        if ui.selectable_label(index == highlight, *choice).clicked() {
                            accepted = Some((*choice).clone());
                        }
                    }
                }
            },
        );
    }
    if let Some(choice) = accepted {
        *value = choice;
        ui.memory_mut(|memory| memory.close_popup());
    }
    *value != before
}

fn model_choices() -> Vec<String> {
    // Keep the same stable selectors exposed by Kaos. A hosted model stays
    // manually enterable, so a live catalog is never a hard dependency for
    // choosing a model.
    //
    // This studio does not depend on `kaos-agent` (it is a framework for
    // systems, not for chat), so it cannot read the fetched model catalogue the
    // way the Kaos windows do. These are its built-ins; the field accepts any
    // selector the parser understands.
    [
        "sim",
        "chaos:expert",
        "chaos:fast",
        "chaos:cheap",
        "anthropic",
        "anthropic:opus",
        "anthropic:sonnet",
        "anthropic:haiku",
        "anthropic:fable",
        "openai",
        "openrouter",
        "openrouter:auto",
        "ollama:qwen3:4b",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_settings_survive_hidden_frames_and_commit_on_blur() {
        let ctx = egui::Context::default();
        let settings = Settings::load();
        let doc = kaos_core::config::documentation("OPENAI_BASE_URL").unwrap();
        let mut drafts = BTreeMap::new();
        let mut writes = Vec::new();
        let mut field = None;
        let mut frame = |visible, events| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if visible {
                            field = Some(
                                ui.make_persistent_id(egui::Id::new(("config-value", doc.key))),
                            );
                            setting_row(
                                ui,
                                &settings,
                                doc,
                                Ink::light(),
                                &[],
                                &mut writes,
                                &mut drafts,
                            );
                        } else {
                            ui.label("another tab");
                        }
                    });
                },
            );
            (field.unwrap(), drafts.get(doc.key).cloned(), writes.clone())
        };
        let key = |key, modifiers: egui::Modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                command: modifiers.ctrl,
                ..modifiers
            },
        };
        let (id, _, _) = frame(true, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        frame(true, vec![]);
        frame(true, vec![key(egui::Key::A, egui::Modifiers::CTRL)]);
        let (_, value, writes) = frame(true, vec![egui::Event::Text("https:".into())]);
        assert_eq!(value.as_deref(), Some("https:"));
        assert!(
            writes.is_empty(),
            "an incomplete URL is not committed while typing"
        );
        frame(false, vec![]);
        frame(false, vec![]);
        let (_, value, _) = frame(true, vec![]);
        assert_eq!(value.as_deref(), Some("https:"));
        ctx.memory_mut(|m| m.request_focus(id));
        frame(true, vec![]);
        frame(true, vec![key(egui::Key::End, egui::Modifiers::NONE)]);
        frame(true, vec![egui::Event::Text("//example.test/v1".into())]);
        let (_, _, writes) = frame(true, vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
        assert_eq!(
            writes,
            vec![(doc.key.to_string(), "https://example.test/v1".into())]
        );
    }
}
