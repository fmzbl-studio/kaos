//! The window, driven from outside it: what `kaos app …` asks for, carried
//! out here on the next frame. See [`kaos_universe::app`].
//!
//! Simple verbs cover ordinary navigation. `call` enters the same structured
//! operation engine used by top-level Gods, and `send` keeps the transport
//! extensible. An agent can therefore drive the complete semantic app surface
//! without bypassing its confirmation, launch-review or rite-approval rules.

use eframe::egui;
use kaos_universe::app::{json, Value};

use crate::chrome::{Command, Place};
use crate::{Editor, Pane};

impl Editor {
    /// Carry out what arrived in the window's inbox, and say the window's
    /// state when it is due. Called once a frame; cheap when nothing came.
    pub(crate) fn serve_app(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.app_window.take() else {
            return;
        };
        let commands = window.take();
        for command in &commands {
            let result = self.obey_app(ctx, command);
            window.answer(command, &result);
        }
        // Discovery and orientation have already answered from this frame.
        // Polling them must not rewrite the full process list on every call.
        let changed = commands
            .iter()
            .any(|command| !matches!(command["do"].as_str(), Some("api" | "state")));
        if changed {
            ctx.request_repaint();
        }
        if window.state_due() || changed {
            window.say_state(&self.app_state());
        }
        self.app_window = Some(window);
        // The inbox is a file: nothing wakes an idle window when a line lands
        // in it, so an idle window looks again twice a second.
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }

    /// Called only by the reviewed operation button in the Plugins tab.
    pub(super) fn run_plugin_operation(
        &mut self,
        registry: &kaos_plugin::registry::Registry,
        ctx: &egui::Context,
        name: &str,
        id: &str,
    ) -> Result<String, String> {
        if self.app_confirmation_pending() {
            return Err("finish the pending decision first".into());
        }
        let mut answer = String::new();
        registry.deliver(name, id, "kaos-app", |action| {
            let operation: Value =
                serde_json::from_str(&action.payload).map_err(|e| e.to_string())?;
            let op = operation["op"].as_str().ok_or("missing operation")?;
            if op.starts_with("plugin.") || !api_document()["arguments"][op].is_object() {
                return Err(
                    "expected a documented app operation outside plugin administration".into(),
                );
            }
            answer = self.apply_surface_operation(ctx, &operation)?.to_string();
            Ok(())
        })?;
        Ok(answer)
    }

    fn obey_app(&mut self, ctx: &egui::Context, command: &Value) -> Result<String, String> {
        let text = |key: &str| command[key].as_str().unwrap_or_default().trim().to_string();
        let request = command["do"].as_str().unwrap_or_default();
        // A modal blocks every underlying click and key in the visual app. The
        // external API must not become a back door through that scrim: until the
        // person answers, callers may inspect the API/state but cannot stack or
        // execute another operation behind the pending decision.
        if self.app_confirmation_pending()
            && !matches!(request, "api" | "state")
            && !(request == "call" && command["operation"]["op"] == "window.show")
        {
            return Err("the window is waiting for the user's input in a visible modal".into());
        }
        match request {
            "state" => Ok(self.window_snapshot(true).to_string()),
            "api" => {
                let mut api = api_document();
                let topic = text("topic");
                if topic.is_empty() {
                    return Ok(api.to_string());
                }
                if topic == "index" {
                    api.as_object_mut().unwrap().remove("arguments");
                    return Ok(api.to_string());
                }
                api["arguments"]
                    .get(&topic)
                    .or_else(|| api["controls"].get(&topic))
                    .or_else(|| api["operations"].get(&topic))
                    .map(Value::to_string)
                    .ok_or_else(|| format!("unknown topic {topic:?}; try index"))
            }
            "call" => {
                let operation = &command["operation"];
                if !operation.is_object() || operation["op"].as_str().is_none() {
                    return Err("call needs an operation object with an `op`".into());
                }
                self.apply_surface_operation(ctx, operation)
                    .map(|result| result.to_string())
            }
            "command" => {
                let name = text("name");
                self.execute(ctx, command_named(&name)?);
                Ok(format!("command: {name}"))
            }
            "open" => {
                let place = place_named(&text("place"))?;
                self.execute(ctx, Command::Go(place));
                Ok(format!("opened {}", text("place")))
            }
            "new" => {
                let kind = text("kind");
                let place = place_named(&kind)?;
                if !matches!(
                    place,
                    Place::Chat
                        | Place::Mandala
                        | Place::Source
                        | Place::Sigils
                        | Place::Drawn
                        | Place::Generation
                        | Place::Sound
                ) {
                    return Err(format!("cannot make a new {kind:?}"));
                };
                self.execute(ctx, Command::New(place));
                Ok(format!("opened a new {kind}"))
            }
            "tab" => {
                let which = text("which");
                match which.as_str() {
                    "next" => self.execute(ctx, Command::NextTab),
                    "previous" | "prev" => self.execute(ctx, Command::PreviousTab),
                    "close" => self.execute(ctx, Command::CloseTab),
                    title => {
                        let wanted = title.to_lowercase();
                        let id = self
                            .tabs
                            .iter()
                            .find(|tab| tab.title.to_lowercase().contains(&wanted))
                            .map(|tab| tab.id)
                            .ok_or_else(|| format!("no tab titled {title:?}"))?;
                        self.tabs.select(id);
                    }
                }
                Ok(format!("tab: {which}"))
            }
            "file" => {
                let path = std::path::PathBuf::from(text("path"));
                self.open_path_in_source(&path)?;
                Ok(format!("opened {}", path.display()))
            }
            "run" => {
                let path = std::path::PathBuf::from(text("path"));
                let source = std::fs::read_to_string(&path)
                    .map_err(|error| format!("could not read {}: {error}", path.display()))?;
                self.open_path_in_source(&path)?;
                self.request_run_options(
                    source,
                    None,
                    Default::default(),
                    crate::runs::Scope::Program,
                    None,
                );
                Ok(format!(
                    "opened {} and its run dialog; the person starts it",
                    path.display()
                ))
            }
            "ask" => {
                let message = text("message");
                if message.is_empty() {
                    return Err("an empty message".into());
                }
                let abraxas = self
                    .abraxas
                    .as_deref_mut()
                    .ok_or("Abraxas is not awake in this window")?;
                let busy = abraxas.abraxas_active();
                abraxas.hear(message);
                Ok(if busy {
                    "queued for Abraxas, after the turn under way".into()
                } else {
                    "Abraxas is on it — its answer lands on Home".into()
                })
            }
            "chat" => {
                let message = text("message");
                if message.is_empty() {
                    return Err("an empty message".into());
                }
                self.ask(message);
                Ok("opened a chat and sent the message".into())
            }
            "multiverse" => {
                let spot = spot_named(&text("spot"));
                self.open_multiverse();
                if let (Some(spot), Some(Pane::Multiverse(studio))) = (spot, self.tabs.active_mut())
                {
                    studio.open_spot(spot);
                }
                Ok("opened the Multiverse".into())
            }
            "model" => {
                let selector = text("selector");
                if selector.is_empty() {
                    return Err("an empty model selector".into());
                }
                self.set_global_model(&selector)?;
                Ok(format!("global model set to {selector}"))
            }
            "cwd" => {
                let path = std::path::PathBuf::from(text("path"));
                self.change_directory(&path)?;
                Ok(format!("working in {}", self.cwd.display()))
            }
            "theme" => {
                let dark = self.ink.dark();
                let flip = match text("mode").as_str() {
                    "toggle" => true,
                    "dark" => !dark,
                    "light" => dark,
                    other => return Err(format!("no theme {other:?}")),
                };
                if flip {
                    self.execute(ctx, Command::ToggleTheme);
                }
                Ok(format!(
                    "theme: {}",
                    if self.ink.dark() { "dark" } else { "light" }
                ))
            }
            "layout" => {
                let command = match text("arrangement").as_str() {
                    "together" => Command::LayoutTogether,
                    "columns" => Command::LayoutColumns,
                    "rows" => Command::LayoutRows,
                    "spiral" => Command::LayoutSpiral,
                    "reset" => Command::LayoutReset,
                    other => return Err(format!("no layout {other:?}")),
                };
                self.execute(ctx, command);
                Ok(format!("layout: {}", text("arrangement")))
            }
            "sequential" => {
                let on = command["on"]
                    .as_bool()
                    .ok_or("sequential needs a boolean on")?;
                kaos_agent::inference::set_sequential(on)?;
                let root = kaos_universe::root::Root::active();
                let store = root.god_store();
                let model = kaos_agent::provider::global_model();
                let sequencer = self.reconcile_sequencer(&store, &root, &model)?;
                Ok(format!(
                    "multiverse sequencer: {} · {sequencer}",
                    if on { "on" } else { "off" },
                ))
            }
            "set" => {
                let (key, value) = (text("key"), text("value"));
                if !kaos_core::config::CONFIG_KEYS.contains(&key.as_str()) {
                    return Err(format!("no setting {key:?} (see kaos /config list)"));
                }
                kaos_core::config::set_value(&key, &value)?;
                std::env::set_var(&key, &value);
                let on = kaos_core::config::enabled(&key);
                match key.as_str() {
                    "KAOS_ALLOW_SUDO" => {
                        kaos_agent::inference::set_multiverse_sudo_allowed(on)?;
                    }
                    "KAOS_FULL_MACHINE_ACCESS" => {
                        kaos_agent::inference::set_full_machine_access(on)?;
                    }
                    "KAOS_SEQUENTIAL" => {
                        kaos_agent::inference::set_sequential(on)?;
                        let root = kaos_universe::root::Root::active();
                        self.reconcile_sequencer(
                            &root.god_store(),
                            &root,
                            &kaos_agent::provider::global_model(),
                        )?;
                    }
                    _ => {}
                }
                Ok(format!("{key} = {value}"))
            }
            "notify" => {
                self.notice = Some(text("text"));
                Ok("shown".into())
            }
            "queue" => {
                let action = text("action");
                let index = command["index"]
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok())
                    .unwrap_or(0);
                self.abraxas
                    .as_deref_mut()
                    .ok_or("Abraxas is not awake in this window")?
                    .control_queue(&action, index)
                    .map(|result| result.to_string())
            }
            "mute" => {
                let on = command["on"].as_bool().ok_or("mute needs a boolean `on`")?;
                self.set_muted(on);
                Ok(format!("voice mute: {}", if on { "on" } else { "off" }))
            }
            "stop-all" => {
                self.execute(ctx, Command::StopAll);
                Ok("asked every active run to stop".into())
            }
            other => Err(format!("the window does not know {other:?}")),
        }
    }

    fn app_confirmation_pending(&self) -> bool {
        self.confirmation.is_some()
            || self.pending_run.is_some()
            || self.chaos_minds.is_some()
            || self.run_notice.is_some()
            || self.detached_notice.is_some()
            || self.file_picker.is_some()
            || self.tabs.iter().any(|tab| {
                matches!(&tab.content, Pane::Chat(chat) if chat.authority.is_none() && chat.pending.is_some())
            })
            || self
                .abraxas
                .as_deref()
                .is_some_and(crate::multiverse::Studio::control_confirmation_pending)
            || self.tabs.iter().any(
                |tab| matches!(&tab.content, Pane::System(pane) if pane.api_confirmation_pending()),
            )
    }

    /// Operations owned by the window rather than one God workspace. The God
    /// and host operation engine remains the fallback, so `call` is one API
    /// over every semantic surface rather than a collection of shell aliases.
    fn apply_surface_operation(
        &mut self,
        ctx: &egui::Context,
        value: &Value,
    ) -> Result<Value, String> {
        use kaos_core::run_model::Lane;
        let value = &canonicalize_op(value);
        let op = value["op"].as_str().unwrap_or_default();
        match op {
            operation if operation.starts_with("plugin.") => {
                let registry = kaos_plugin::registry::Registry::for_project(self.plugin_root());
                let answer = crate::plugin_api::call(&registry, value)?;
                if matches!(self.tabs.active(), Some(Pane::Plugins(_)))
                    && matches!(
                        operation,
                        "plugin.install"
                            | "plugin.update"
                            | "plugin.configure"
                            | "plugin.enable"
                            | "plugin.disable"
                            | "plugin.run"
                    )
                {
                    self.open_plugins();
                }
                Ok(answer)
            }
            "window.show" => {
                self.set_window_visible(ctx, true);
                Ok(json!({"visible":true}))
            }
            "window.hide" => {
                if !self.keep_working_when_closed() {
                    return Err("enable Keep working when closed before hiding the window".into());
                }
                self.set_window_visible(ctx, false);
                Ok(json!({"visible":false,"working":true}))
            }
            "attention.post" => self.post_attention(value),
            "attention.update" => self.update_attention(value),
            "attention.list" => {
                self.refresh_inbox(true);
                Ok(
                    json!({"items":self.inbox.items.iter().map(kaos_universe::attention::Item::saved).collect::<Vec<_>>()}),
                )
            }
            // Loom is a Multiverse tab pinned to its workstation; the rest of
            // `tab.open` is the shared surface operation.
            "tab.open" if value["kind"].as_str() == Some("loom") => {
                self.open_loom();
                Ok(json!({"tab":self.tabs.active_id().map(|id| id.0),"kind":"loom"}))
            }
            "multiverse.agents" => self
                .abraxas
                .as_deref_mut()
                .ok_or("Abraxas is not awake in this window")?
                .roster_page(value),
            "multiverse.state" => self
                .abraxas
                .as_deref()
                .ok_or_else(|| "Abraxas is not awake in this window".to_string())
                .map(crate::multiverse::Studio::app_state),
            "multiverse.control" => self
                .abraxas
                .as_deref_mut()
                .ok_or("Abraxas is not awake in this window")?
                .app_control(value),
            "chat.send" => {
                let id = chat_tab(self, value)?;
                let message = text_of(value, "message")?;
                let default_model = self.runs.model.trim().to_string();
                let session = match self.tabs.get_mut(id) {
                    Some(Pane::Chat(chat)) => {
                        chat.begin_from_browser(&default_model);
                        chat.session.id.clone()
                    }
                    _ => return Err("tab is not a chat".into()),
                };
                if self.actions.session_active(&session) {
                    if let Some(Pane::Chat(chat)) = self.tabs.get_mut(id) {
                        chat.queued.push(message);
                    }
                    Ok(json!({"tab":id.0,"session":session,"status":"queued"}))
                } else {
                    self.dispatch_chat_turn(&session, message);
                    let awaiting = self.tabs.get(id).is_some_and(
                        |pane| matches!(pane, Pane::Chat(chat) if chat.authority.is_none()),
                    );
                    Ok(json!({"tab":id.0,"session":session,
                        "status":if awaiting { "awaiting_authority" } else { "started" }}))
                }
            }
            "chat.resume" => {
                let session = text_of(value, "session")?;
                self.resume_chat(&session);
                let tab = self
                    .tabs
                    .iter()
                    .find_map(|tab| {
                        matches!(&tab.content, Pane::Chat(chat) if chat.session.id == session)
                            .then_some(tab.id.0)
                    })
                    .ok_or("conversation could not be opened")?;
                Ok(json!({"tab":tab,"session":session}))
            }
            "chat.control" => {
                let id = chat_tab(self, value)?;
                let action = text_of(value, "action")?;
                let session = match self.tabs.get(id) {
                    Some(Pane::Chat(chat)) => chat.session.id.clone(),
                    _ => return Err("tab is not a chat".into()),
                };
                match action.as_str() {
                    "stop" => {
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Stop conversation?",
                            "Stop this conversation's active model turn and discard its queued messages?",
                            move |app| {
                                let cancelled = app.actions.cancel_session(&session, &app.cwd);
                                if let Some(chat) = app.chat_pane_mut(&session) {
                                    let queued = chat.queued.len();
                                    chat.queued.clear();
                                    chat.notice = Some(if cancelled {
                                        format!("model turn stopped · {queued} queued message(s) cleared")
                                    } else {
                                        "queued chat messages cleared".to_string()
                                    });
                                }
                            },
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                    }
                    "request-authority" => {
                        if let Some(Pane::Chat(chat)) = self.tabs.get_mut(id) {
                            chat.authority = None;
                            chat.pending = Some(String::new());
                        }
                        Ok(json!({"tab":id.0,"status":"awaiting_authority"}))
                    }
                    "clear-queue" => {
                        let cleared = if let Some(Pane::Chat(chat)) = self.tabs.get_mut(id) {
                            let count = chat.queued.len();
                            chat.queued.clear();
                            count
                        } else {
                            0
                        };
                        Ok(json!({"tab":id.0,"cleared":cleared}))
                    }
                    "auto" | "background" | "knowledge" => {
                        let on = value["on"].as_bool().ok_or("control needs boolean `on`")?;
                        if let Some(Pane::Chat(chat)) = self.tabs.get_mut(id) {
                            match action.as_str() {
                                "auto" => chat.auto = on,
                                "background" => chat.background = on,
                                _ => {
                                    chat.session.knowledge = on;
                                    let _ = kaos_core::sessions::Store::default_store()
                                        .save(&chat.session);
                                }
                            }
                        }
                        Ok(json!({"tab":id.0,"action":action,"on":on}))
                    }
                    "model" => {
                        let model = text_of(value, "model")?;
                        if let Some(Pane::Chat(chat)) = self.tabs.get_mut(id) {
                            chat.session.model.clone_from(&model);
                            let _ = kaos_core::sessions::Store::default_store().save(&chat.session);
                        }
                        Ok(json!({"tab":id.0,"model":model,"applies":"next turn"}))
                    }
                    other => Err(format!("unknown chat control {other:?}")),
                }
            }
            "chat.delete" => {
                let session = text_of(value, "session")?;
                let title = kaos_core::sessions::Store::default_store()
                    .load(&session)
                    .map_err(|error| format!("could not load conversation: {error}"))?
                    .title();
                crate::Confirmation::ask(
                    &mut self.confirmation,
                    "Delete conversation?",
                    format!("Permanently delete \"{title}\"?"),
                    move |app| {
                        let result = kaos_core::sessions::Store::default_store().delete(&session);
                        if let Err(error) = result {
                            app.notice = Some(format!("Could not delete conversation: {error}"));
                        }
                    },
                );
                Ok(json!({"status":"awaiting_confirmation"}))
            }
            "source.control" => {
                let id = source_tab(self, value)?;
                let action = text_of(value, "action")?;
                match action.as_str() {
                    "format" => {
                        let source = match self.tabs.get(id) {
                            Some(Pane::Source(pane)) => pane.editor.source().to_string(),
                            _ => return Err("tab is not a Source editor".into()),
                        };
                        let expr = rebis_lang::parse(&source).map_err(|error| error.to_string())?;
                        if let Some(Pane::Source(pane)) = self.tabs.get_mut(id) {
                            pane.editor.replace(rebis_lang::pretty_format(&expr));
                            pane.notice = Some("formatted canonical Rebis".into());
                        }
                        Ok(json!({"tab":id.0,"formatted":true}))
                    }
                    "run" => {
                        let (program, block, path) = match self.tabs.get(id) {
                            Some(Pane::Source(pane)) => {
                                let (program, block) = pane.run_options_source()?;
                                let path = (!pane.file_path.trim().is_empty())
                                    .then(|| self.resolve_path(&pane.file_path));
                                (program, block, path)
                            }
                            _ => return Err("tab is not a Source editor".into()),
                        };
                        let scope = if block.is_some() {
                            crate::runs::Scope::Block
                        } else {
                            crate::runs::Scope::Program
                        };
                        self.request_run_options(
                            program,
                            block,
                            std::collections::HashSet::new(),
                            scope,
                            path,
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_launch_settings"}))
                    }
                    "mandala" | "generation" | "sound" => {
                        let source = match self.tabs.get(id) {
                            Some(Pane::Source(pane)) => pane.editor.source().to_string(),
                            _ => return Err("tab is not a Source editor".into()),
                        };
                        match action.as_str() {
                            "mandala" => {
                                let mandala = crate::Mandala::from_rebis(&source)
                                    .map_err(|error| error.to_string())?;
                                self.tabs
                                    .open("mandala", Pane::Mandala(crate::Doc::drawn(mandala)));
                            }
                            "generation" => self.open_generation_from_source(source),
                            _ => self.open_music_from_source(source, Some(id)),
                        }
                        Ok(json!({"tab":self.tabs.active_id().map(|tab| tab.0),"kind":action}))
                    }
                    "search" => {
                        let query = value["query"].as_str().unwrap_or_default().to_string();
                        if let Some(Pane::Source(pane)) = self.tabs.get_mut(id) {
                            pane.search.clone_from(&query);
                        }
                        Ok(json!({"tab":id.0,"query":query}))
                    }
                    "projection" => {
                        let projection = text_of(value, "projection")?;
                        let projection_value = match projection.as_str() {
                            "editor" => crate::SourceProjection::Editor,
                            "tree" => crate::SourceProjection::Tree,
                            "mandala" => crate::SourceProjection::Mandala,
                            other => return Err(format!("unknown source projection {other:?}")),
                        };
                        if let Some(Pane::Source(pane)) = self.tabs.get_mut(id) {
                            pane.projection = projection_value;
                        }
                        Ok(json!({"tab":id.0,"projection":projection}))
                    }
                    other => Err(format!("unknown source control {other:?}")),
                }
            }
            "mandala.control" => {
                let id = mandala_tab(self, value)?;
                let action = text_of(value, "action")?;
                match action.as_str() {
                    "undo" | "redo" => {
                        let changed = match self.tabs.get_mut(id) {
                            Some(Pane::Mandala(doc)) if action == "undo" => doc.undo(),
                            Some(Pane::Mandala(doc)) => doc.redo(),
                            _ => return Err("tab is not a mandala".into()),
                        };
                        Ok(json!({"tab":id.0,"action":action,"changed":changed}))
                    }
                    "clear" => {
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Clear mandala?",
                            "Remove every form from this mandala?",
                            move |app| {
                                if let Some(Pane::Mandala(doc)) = app.tabs.get_mut(id) {
                                    if !doc.mandala.is_empty() {
                                        doc.checkpoint();
                                        doc.mandala = crate::Mandala::new();
                                        doc.reset_interaction();
                                    }
                                }
                            },
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                    }
                    "fit" => {
                        if let Some(Pane::Mandala(doc)) = self.tabs.get_mut(id) {
                            match doc.canvas_mode {
                                crate::CanvasMode::Planar => doc.show_everything(),
                                crate::CanvasMode::Spatial => {
                                    doc.camera = crate::SpatialCamera::default()
                                }
                            }
                        }
                        Ok(json!({"tab":id.0,"fit":true}))
                    }
                    "mode" => {
                        let mode = text_of(value, "mode")?;
                        let selected = match mode.as_str() {
                            "planar" | "2d" => crate::CanvasMode::Planar,
                            "spatial" | "3d" => crate::CanvasMode::Spatial,
                            other => return Err(format!("unknown mandala mode {other:?}")),
                        };
                        if let Some(Pane::Mandala(doc)) = self.tabs.get_mut(id) {
                            doc.canvas_mode = selected;
                            if selected == crate::CanvasMode::Planar {
                                doc.show_everything();
                            }
                        }
                        Ok(json!({"tab":id.0,"mode":mode}))
                    }
                    "run" => {
                        self.tabs.select(id);
                        self.run_mandala();
                        Ok(json!({"tab":id.0,"status":"awaiting_launch_settings"}))
                    }
                    "source" | "generation" | "sound" | "export-pdf" => {
                        let source = match self.tabs.get(id) {
                            Some(Pane::Mandala(doc)) => {
                                doc.mandala.to_rebis().map_err(|error| error.to_string())?
                            }
                            _ => return Err("tab is not a mandala".into()),
                        };
                        match action.as_str() {
                            "source" => {
                                self.tabs.open(
                                    "source",
                                    Pane::Source(crate::SourcePane::with_text(source)),
                                );
                            }
                            "generation" => self.open_generation_from_source(source),
                            "sound" => self.open_music_from_source(source, Some(id)),
                            _ => {
                                let path = self.resolve_path(&text_of(value, "path")?);
                                let doc = match self.tabs.get(id) {
                                    Some(Pane::Mandala(doc)) => doc,
                                    _ => return Err("tab is not a mandala".into()),
                                };
                                crate::pdf::save(
                                    &doc.mandala,
                                    &doc.squared,
                                    crate::theme::Ink::load(),
                                    &path,
                                )?;
                                return Ok(json!({"tab":id.0,"exported":path}));
                            }
                        }
                        Ok(json!({"tab":self.tabs.active_id().map(|tab| tab.0),"kind":action}))
                    }
                    "reset-spatial" => {
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Reset piece positions?",
                            "Discard custom 3D positions for every piece?",
                            move |app| {
                                if let Some(Pane::Mandala(doc)) = app.tabs.get_mut(id) {
                                    doc.checkpoint();
                                    doc.mandala.reset_spatial_offsets();
                                }
                            },
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                    }
                    other => Err(format!("unknown mandala control {other:?}")),
                }
            }
            "sigil.list" => {
                let query = value["query"].as_str().unwrap_or_default();
                let entries = kaos_core::sigils::Library::default_library()
                    .search_catalog(query)
                    .into_iter()
                    .map(|entry| {
                        json!({"name":entry.name,"bytes":entry.bytes,"read_only":entry.read_only})
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"query":query,"entries":entries}))
            }
            "sigil.read" => {
                let name = text_of(value, "name")?;
                let source = kaos_core::sigils::Library::default_library()
                    .load_catalog(&name)
                    .map_err(|error| error.to_string())?;
                Ok(json!({"name":name,"source":source}))
            }
            "sigil.save" => {
                let name = text_of(value, "name")?;
                let source = value["source"].as_str().ok_or("missing source")?;
                rebis_lang::parse(source).map_err(|error| error.to_string())?;
                let path = kaos_core::sigils::Library::default_library()
                    .save(&name, source)
                    .map_err(|error| error.to_string())?;
                Ok(json!({"name":name,"saved":path}))
            }
            "sigil.delete" => {
                let name = text_of(value, "name")?;
                let library = kaos_core::sigils::Library::default_library();
                if !library.exists(&name) {
                    return Err("saved sigil does not exist or is read-only".into());
                }
                let target = name.clone();
                crate::Confirmation::ask(
                    &mut self.confirmation,
                    "Delete sigil?",
                    format!("Permanently delete the saved sigil '{name}'?"),
                    move |app| {
                        if let Err(error) = library.delete(&target) {
                            app.notice = Some(format!("could not delete {target}: {error}"));
                        }
                    },
                );
                Ok(json!({"name":name,"status":"awaiting_confirmation"}))
            }
            "sigil.open" => {
                let name = text_of(value, "name")?;
                let view = value["view"].as_str().unwrap_or("source");
                let library = kaos_core::sigils::Library::default_library();
                let source = library
                    .load_catalog(&name)
                    .map_err(|error| error.to_string())?;
                match view {
                    "source" => {
                        let read_only = !library.exists(&name);
                        self.tabs.open(
                            name.clone(),
                            Pane::Source(crate::SourcePane {
                                name: name.clone(),
                                notice: read_only.then(|| {
                                    "embedded module · read only · choose a new sigil name to save a copy"
                                        .to_string()
                                }),
                                ..crate::SourcePane::with_text(source)
                            }),
                        );
                    }
                    "mandala" => {
                        let mandala = crate::Mandala::from_rebis(&source)
                            .map_err(|error| error.to_string())?;
                        self.tabs
                            .open(name.clone(), Pane::Mandala(crate::Doc::drawn(mandala)));
                    }
                    "chat" => {
                        self.actions.attach_text(format!("{name}.rebis"), source);
                        self.tabs
                            .open("chat", Pane::Chat(crate::ChatPane::default()));
                        if let Some(Pane::Chat(chat)) = self.tabs.active_mut() {
                            chat.browsing = false;
                            chat.input = format!(
                                "Inspect the attached {name} sigil and propose a concrete improvement."
                            );
                        }
                    }
                    other => return Err(format!("unknown sigil view {other:?}")),
                }
                Ok(json!({"name":name,"view":view,"tab":self.tabs.active_id().map(|tab|tab.0)}))
            }
            "drawn.state" => {
                let id = drawn_tab(self, value)?;
                let pane = match self.tabs.get(id) {
                    Some(Pane::Ink(pane)) => pane,
                    _ => return Err("tab is not a drawn sigil".into()),
                };
                let wall = kaos_core::ink::Wall::default_wall();
                Ok(json!({
                    "tab":id.0,"name":pane.name,"desire":pane.desire,
                    "scaffold":pane.scaffold,"pen":pane.pen.max(1.0),
                    "marks":pane.sigil.strokes.len(),"undo":pane.undone.len(),
                    "stack":pane.stack.pictures,"said":pane.stack.said,
                    "retention":if pane.stack.keeps_the_desire() { "keep" } else { "lose" },
                    "wall":wall.names(),"notice":pane.notice
                }))
            }
            "drawn.control" => {
                let id = drawn_tab(self, value)?;
                let action = text_of(value, "action")?;
                match action.as_str() {
                    "stroke" => {
                        let points = value["points"]
                            .as_array()
                            .ok_or("stroke needs a points array")?;
                        let width =
                            value["width"]
                                .as_f64()
                                .unwrap_or_else(|| match self.tabs.get(id) {
                                    Some(Pane::Ink(pane)) => f64::from(pane.pen.max(1.0)),
                                    _ => 3.0,
                                });
                        if !width.is_finite() {
                            return Err("stroke width must be finite".into());
                        }
                        let mut stroke = kaos_core::ink::Stroke::new(width.clamp(1.0, 12.0) as f32);
                        for point in points {
                            let pair = point.as_array().ok_or("each point must be [x,y]")?;
                            if pair.len() != 2 {
                                return Err("each point must be [x,y]".into());
                            }
                            let (x, y) = (
                                pair[0].as_f64().ok_or("point x must be a number")?,
                                pair[1].as_f64().ok_or("point y must be a number")?,
                            );
                            if !x.is_finite() || !y.is_finite() {
                                return Err("stroke points must be finite".into());
                            }
                            stroke.add(x as f32, y as f32);
                        }
                        if stroke.is_empty() {
                            return Err("a stroke needs at least one point".into());
                        }
                        if let Some(Pane::Ink(pane)) = self.tabs.get_mut(id) {
                            pane.undone.clear();
                            pane.sigil.strokes.push(stroke);
                        }
                        Ok(
                            json!({"tab":id.0,"marks":match self.tabs.get(id) { Some(Pane::Ink(pane)) => pane.sigil.strokes.len(), _ => 0 }}),
                        )
                    }
                    "set" => {
                        let pane = match self.tabs.get_mut(id) {
                            Some(Pane::Ink(pane)) => pane,
                            _ => return Err("tab is not a drawn sigil".into()),
                        };
                        if let Some(name) = value["name"].as_str() {
                            pane.name = name.to_string();
                        }
                        if let Some(desire) = value["desire"].as_str() {
                            pane.desire = desire.to_string();
                        }
                        if let Some(said) = value["said"].as_str() {
                            pane.stack.said = said.to_string();
                        }
                        if let Some(scaffold) = value["scaffold"].as_bool() {
                            pane.scaffold = scaffold;
                        }
                        if let Some(pen) = value["pen"].as_f64() {
                            if !pen.is_finite() {
                                return Err("pen must be finite".into());
                            }
                            pane.pen = pen.clamp(1.0, 12.0) as f32;
                        }
                        Ok(json!({"tab":id.0,"applied":true}))
                    }
                    "undo" | "redo" => {
                        let changed = match self.tabs.get_mut(id) {
                            Some(Pane::Ink(pane)) if action == "undo" => pane
                                .sigil
                                .strokes
                                .pop()
                                .map(|stroke| pane.undone.push(stroke))
                                .is_some(),
                            Some(Pane::Ink(pane)) => pane
                                .undone
                                .pop()
                                .map(|stroke| pane.sigil.strokes.push(stroke))
                                .is_some(),
                            _ => false,
                        };
                        Ok(json!({"tab":id.0,"action":action,"changed":changed}))
                    }
                    "erase" => {
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Erase drawing?",
                            "Erase all marks and the drawing's undo history? This cannot be undone.",
                            move |app| {
                                if let Some(Pane::Ink(pane)) = app.tabs.get_mut(id) {
                                    pane.undone.clear();
                                    pane.sigil.strokes.clear();
                                }
                            },
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                    }
                    "commit" => {
                        let retention = value["retention"].as_str().unwrap_or("keep");
                        if matches!(self.tabs.get(id), Some(Pane::Ink(pane)) if pane.sigil.is_empty())
                        {
                            return Err("the drawing is empty".into());
                        }
                        match retention {
                            "keep" => {
                                if let Some(Pane::Ink(pane)) = self.tabs.get_mut(id) {
                                    crate::commit_ink(pane, kaos_core::ink::Retention::Keep);
                                }
                                Ok(json!({"tab":id.0,"retention":"keep","committed":true}))
                            }
                            "lose" => {
                                crate::Confirmation::ask(
                                    &mut self.confirmation,
                                    "Charge and lose desire?",
                                    "Keep the glyph and permanently discard its written desire? This cannot be undone.",
                                    move |app| {
                                        if let Some(Pane::Ink(pane)) = app.tabs.get_mut(id) {
                                            crate::commit_ink(pane, kaos_core::ink::Retention::Lose);
                                        }
                                    },
                                );
                                Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                            }
                            other => Err(format!("unknown retention {other:?}")),
                        }
                    }
                    "wall-stack" => {
                        let name = text_of(value, "name")?;
                        let (_, picture) = kaos_core::ink::Wall::default_wall()
                            .paths(&name)
                            .map_err(|error| error.to_string())?;
                        if !picture.exists() {
                            return Err("drawn sigil does not exist".into());
                        }
                        if let Some(Pane::Ink(pane)) = self.tabs.get_mut(id) {
                            pane.stack.push(picture.clone());
                            pane.notice = format!("`{name}` stacked");
                        }
                        Ok(json!({"tab":id.0,"stacked":picture}))
                    }
                    "wall-open" => {
                        let name = text_of(value, "name")?;
                        let drawn = kaos_core::ink::Wall::default_wall()
                            .load(&name)
                            .map_err(|error| error.to_string())?;
                        let open = move |pane: &mut crate::InkPane| {
                            pane.sigil = drawn.clone();
                            pane.undone.clear();
                            pane.name.clone_from(&name);
                            pane.notice = format!("`{name}` opened");
                        };
                        if matches!(self.tabs.get(id), Some(Pane::Ink(pane)) if !pane.sigil.is_empty())
                        {
                            crate::Confirmation::ask(
                                &mut self.confirmation,
                                "Discard drawing?",
                                "Discard the current drawing and open the saved sigil?",
                                move |app| {
                                    if let Some(Pane::Ink(pane)) = app.tabs.get_mut(id) {
                                        open(pane);
                                    }
                                },
                            );
                            Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                        } else {
                            if let Some(Pane::Ink(pane)) = self.tabs.get_mut(id) {
                                open(pane);
                            }
                            Ok(json!({"tab":id.0,"opened":true}))
                        }
                    }
                    "wall-forget" => {
                        let name = text_of(value, "name")?;
                        kaos_core::ink::Wall::default_wall()
                            .load(&name)
                            .map_err(|_| "drawn sigil does not exist")?;
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Delete drawn sigil?",
                            format!("Permanently delete '{name}' from the wall?"),
                            move |app| {
                                let outcome = kaos_core::ink::Wall::default_wall().forget(&name);
                                if let Some(Pane::Ink(pane)) = app.tabs.get_mut(id) {
                                    pane.notice = match outcome {
                                        Ok(()) => format!("`{name}` forgotten"),
                                        Err(error) => error.to_string(),
                                    };
                                }
                            },
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                    }
                    "stack-remove" => {
                        let index = usize::try_from(number_of(value, "index")?)
                            .map_err(|_| "stack index out of range")?;
                        let picture = match self.tabs.get(id) {
                            Some(Pane::Ink(pane)) => pane.stack.pictures.get(index).cloned(),
                            _ => None,
                        }
                        .ok_or("stack index out of range")?;
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Remove stacked sigil?",
                            format!("Remove {} from this stack?", picture.display()),
                            move |app| {
                                if let Some(Pane::Ink(pane)) = app.tabs.get_mut(id) {
                                    if pane.stack.pictures.get(index) == Some(&picture) {
                                        pane.stack.pictures.remove(index);
                                    }
                                }
                            },
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                    }
                    "stack-clear" => {
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Clear sigil stack?",
                            "Remove every sigil and the optional text from this stack?",
                            move |app| {
                                if let Some(Pane::Ink(pane)) = app.tabs.get_mut(id) {
                                    pane.stack.clear();
                                }
                            },
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                    }
                    "ask" => {
                        let program = match self.tabs.get(id) {
                            Some(Pane::Ink(pane)) if !pane.stack.is_empty() => pane.stack.program(),
                            Some(Pane::Ink(_)) => return Err("the sigil stack is empty".into()),
                            _ => return Err("tab is not a drawn sigil".into()),
                        };
                        self.request_run_options(
                            program,
                            None,
                            Default::default(),
                            crate::runs::Scope::Program,
                            None,
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_launch_settings"}))
                    }
                    "export-png" => {
                        let path = self.resolve_path(&text_of(value, "path")?);
                        let size = value["size"]
                            .as_u64()
                            .and_then(|size| usize::try_from(size).ok())
                            .unwrap_or(512)
                            .clamp(32, 2048);
                        let pane = match self.tabs.get(id) {
                            Some(Pane::Ink(pane)) => pane,
                            _ => return Err("tab is not a drawn sigil".into()),
                        };
                        if pane.sigil.is_empty() {
                            return Err("the drawing is empty".into());
                        }
                        pane.sigil
                            .raster(size)
                            .write_png(&path)
                            .map_err(|error| error.to_string())?;
                        Ok(json!({"tab":id.0,"exported":path,"size":size}))
                    }
                    other => Err(format!("unknown drawn control {other:?}")),
                }
            }
            "generation.state" => {
                let id = generation_tab(self, value)?;
                let pane = match self.tabs.get(id) {
                    Some(Pane::Automata(pane)) => pane,
                    _ => return Err("tab is not a generation".into()),
                };
                Ok(json!({
                    "tab":id.0,"origin":pane.origin,"run":pane.run,"running":pane.running,
                    "interval":pane.interval,"generation":pane.machine.generation,
                    "cells":pane.machine.cells.len(),"prompts":pane.machine.prompts_seen,
                    "answers":pane.machine.answers_seen,"entropy":pane.machine.entropy,
                    "dead":pane.machine.dead_count()
                }))
            }
            "generation.control" => {
                let id = generation_tab(self, value)?;
                let action = text_of(value, "action")?;
                let pane = match self.tabs.get_mut(id) {
                    Some(Pane::Automata(pane)) => pane,
                    _ => return Err("tab is not a generation".into()),
                };
                match action.as_str() {
                    "play" => pane.running = true,
                    "pause" => pane.running = false,
                    "toggle" => pane.running = !pane.running,
                    "step" => pane.machine.step(),
                    "speed" => {
                        let interval = value["interval"]
                            .as_f64()
                            .ok_or("speed needs a numeric interval")?;
                        if !interval.is_finite() {
                            return Err("interval must be finite".into());
                        }
                        pane.interval = interval.clamp(0.02, 1.0) as f32;
                    }
                    other => return Err(format!("unknown generation control {other:?}")),
                }
                Ok(
                    json!({"tab":id.0,"running":pane.running,"interval":pane.interval,"generation":pane.machine.generation}),
                )
            }
            "sound.state" => {
                let id = sound_tab(self, value)?;
                let pane = match self.tabs.get_mut(id) {
                    Some(Pane::Music(pane)) => pane,
                    _ => return Err("tab is not sound".into()),
                };
                let sounding = pane.desk.sounding();
                Ok(json!({
                    "tab":id.0,"origin":pane.origin,"from":pane.from.map(|tab|tab.0),
                    "playing":sounding,"looping":pane.looping,"loaded":pane.desk.loaded(),
                    "notes":pane.desk.score.notes.len(),"seconds":pane.desk.score.seconds,
                    "message":pane.desk.message,"tuning":{
                        "root_hz":pane.desk.tuning.root_hz,"pace":pane.desk.tuning.pace,
                        "partials":pane.desk.tuning.partials,"octaves":pane.desk.tuning.octaves,
                        "timbre":pane.desk.tuning.timbre.name()
                    }
                }))
            }
            "sound.control" => {
                let id = sound_tab(self, value)?;
                let action = text_of(value, "action")?;
                match action.as_str() {
                    "reread" => {
                        let from = match self.tabs.get(id) {
                            Some(Pane::Music(pane)) => pane.from,
                            _ => None,
                        };
                        let source = match from.and_then(|from| self.tabs.get(from)) {
                            Some(Pane::Source(pane)) => pane.editor.source().to_string(),
                            Some(Pane::Mandala(doc)) => {
                                doc.mandala.to_rebis().map_err(|error| error.to_string())?
                            }
                            _ => return Err("the tab this sound came from is gone".into()),
                        };
                        if let Some(Pane::Music(pane)) = self.tabs.get_mut(id) {
                            pane.desk.read(&source)?;
                        }
                    }
                    "export" => {
                        let path = self.resolve_path(&text_of(value, "path")?);
                        if let Some(Pane::Music(pane)) = self.tabs.get_mut(id) {
                            pane.desk.export(&path)?;
                        }
                        return Ok(json!({"tab":id.0,"exported":path}));
                    }
                    _ => {
                        let pane = match self.tabs.get_mut(id) {
                            Some(Pane::Music(pane)) => pane,
                            _ => return Err("tab is not sound".into()),
                        };
                        match action.as_str() {
                            "play" => pane.desk.play(),
                            "stop" => pane.desk.stop(),
                            "loop" => {
                                pane.looping =
                                    value["on"].as_bool().ok_or("loop needs boolean on")?
                            }
                            "tune" => {
                                if let Some(root) = value["root_hz"].as_f64() {
                                    if !root.is_finite() {
                                        return Err("root_hz must be finite".into());
                                    }
                                    pane.desk.tuning.root_hz = root.clamp(40.0, 880.0);
                                }
                                if let Some(pace) = value["pace"].as_f64() {
                                    if !pace.is_finite() {
                                        return Err("pace must be finite".into());
                                    }
                                    pane.desk.tuning.pace = pace.clamp(0.03, 1.0);
                                }
                                if let Some(partials) = value["partials"].as_u64() {
                                    pane.desk.tuning.partials =
                                        usize::try_from(partials).unwrap_or(6).clamp(1, 6);
                                }
                                if let Some(octaves) = value["octaves"].as_u64() {
                                    pane.desk.tuning.octaves =
                                        usize::try_from(octaves).unwrap_or(6).clamp(1, 6);
                                }
                                if let Some(timbre) = value["timbre"].as_str() {
                                    pane.desk.tuning.timbre = match timbre {
                                        "sine" => kaos_core::music::Timbre::Sine,
                                        "triangle" => kaos_core::music::Timbre::Triangle,
                                        "saw" => kaos_core::music::Timbre::Saw,
                                        "square" => kaos_core::music::Timbre::Square,
                                        other => return Err(format!("unknown timbre {other:?}")),
                                    };
                                }
                                pane.desk.retune();
                            }
                            other => return Err(format!("unknown sound control {other:?}")),
                        }
                    }
                }
                Ok(json!({"tab":id.0,"action":action,"applied":true}))
            }
            #[cfg(feature = "browser")]
            "web.state" => {
                let id = web_tab(self, value)?;
                let pane = match self.tabs.get(id) {
                    Some(Pane::Web(pane)) => pane,
                    _ => return Err("tab is not web".into()),
                };
                Ok(json!({
                    "tab":id.0,"input":pane.input,"what":pane.what,"result":pane.result,
                    "installing":pane.installing.is_some(),"renderer_ready":kaos_browser::ready(),
                    "can_watch":kaos_browser::can_watch(),
                    "watching":kaos_browser::Visibility::configured().visible(),
                    "status":kaos_agent::browsing::status()
                }))
            }
            #[cfg(feature = "browser")]
            "web.control" => {
                let id = web_tab(self, value)?;
                let action = text_of(value, "action")?;
                match action.as_str() {
                    "read" | "search" | "crawl" => {
                        let input = value["input"]
                            .as_str()
                            .or_else(|| match self.tabs.get(id) {
                                Some(Pane::Web(pane)) => Some(pane.input.as_str()),
                                _ => None,
                            })
                            .map(str::trim)
                            .filter(|input| !input.is_empty())
                            .ok_or("web control needs a non-empty input")?
                            .to_string();
                        let result = match action.as_str() {
                            "read" if input.starts_with("http") => {
                                kaos_agent::browsing::read(&input)
                            }
                            "read" | "search" => kaos_agent::browsing::search(
                                &input,
                                value["limit"].as_u64().unwrap_or(8).clamp(1, 50) as usize,
                            ),
                            _ => kaos_agent::browsing::crawl(
                                std::slice::from_ref(&input),
                                value["scope"].as_str().unwrap_or("origin"),
                                value["pages"].as_u64().unwrap_or(25).clamp(1, 200) as usize,
                                value["depth"].as_u64().unwrap_or(2).clamp(0, 8) as usize,
                            ),
                        };
                        if let Some(Pane::Web(pane)) = self.tabs.get_mut(id) {
                            pane.input.clone_from(&input);
                            pane.what = format!("{action} {input}");
                            pane.result = result.clone();
                        }
                        Ok(json!({"tab":id.0,"action":action,"input":input,"result":result}))
                    }
                    "watch" => {
                        let on = value["on"].as_bool().ok_or("watch needs boolean on")?;
                        let exported = kaos_browser::config::export(on);
                        kaos_core::config::set_value(
                            kaos_browser::visibility::VISIBLE_ENV,
                            exported,
                        )?;
                        std::env::set_var(kaos_browser::visibility::VISIBLE_ENV, exported);
                        Ok(json!({"tab":id.0,"watching":on}))
                    }
                    "install" => {
                        self.tabs.select(id);
                        self.install_browser(ctx);
                        Ok(json!({"tab":id.0,"status":"installing"}))
                    }
                    "uninstall" => {
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Uninstall Chromium?",
                            "Remove Kaos's downloaded Chromium? Browser tools will fall back to HTTP until it is installed again.",
                            Self::uninstall_browser,
                        );
                        Ok(json!({"tab":id.0,"status":"awaiting_confirmation"}))
                    }
                    other => Err(format!("unknown web control {other:?}")),
                }
            }
            "run.read" => {
                let id = number_of(value, "run")?;
                let run = self
                    .runs
                    .runs
                    .iter()
                    .find(|run| run.id == id)
                    .ok_or("unknown run")?;
                Ok(json!({
                    "run":id,"state":run.status_label(),"paused":run.paused,
                    "model":run.model,"mode":format!("{:?}",run.mode).to_lowercase(),
                    "lane":format!("{:?}",run.lane).to_lowercase(),
                    "cwd":run.working_dir,"source_path":run.source_path,
                    "source":run.source,"input":run.input,
                    "output":run.output.iter().cloned().collect::<Vec<_>>(),
                    "awaiting_input":run.awaiting_port(),"question":run.awaited_question(),
                    "fork":run.awaiting_fork().map(|fork| json!({"left":fork.left,"right":fork.right})),
                    "process":run.detached.as_deref().or(run.registry.as_deref()),
                    "pid":run.pid,"parent":run.lineage.parent,"god_workspace":run.god_workspace
                }))
            }
            "run.retry" => {
                let id = number_of(value, "run")?;
                let run = self
                    .runs
                    .runs
                    .iter()
                    .find(|run| run.id == id)
                    .ok_or("unknown run")?;
                if value["workspace"].as_str().is_some() || run.god_workspace.is_some() {
                    return self.apply_app_operation(ctx, value);
                }
                if !run.state.terminal() {
                    return Err("only an ended run can be retried".into());
                }
                self.request_run_resume(id);
                Ok(json!({"run":id,"status":"awaiting_launch_settings"}))
            }
            "run.permission" => {
                let id = number_of(value, "run")?;
                let decision = text_of(value, "decision")?;
                let state = self
                    .runs
                    .runs
                    .iter()
                    .find(|run| run.id == id)
                    .map(|run| run.state)
                    .ok_or("unknown run")?;
                if state != kaos_core::run_model::State::AwaitingPermission {
                    return Err("run is not awaiting permission".into());
                }
                self.runs.selected = Some(id);
                match decision.as_str() {
                    "once" | "allow-once" => self
                        .runs
                        .grant_selected(crate::runs::Authority::Once, &self.cwd),
                    "session" | "allow-session" => self
                        .runs
                        .grant_selected(crate::runs::Authority::Session, &self.cwd),
                    "deny" => {
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "DENY PERMISSION?",
                            format!("Deny permission and cancel run #{id}?"),
                            move |app| {
                                app.runs.selected = Some(id);
                                app.runs.deny_selected();
                            },
                        );
                        return Ok(json!({"run":id,"status":"awaiting_confirmation"}));
                    }
                    other => return Err(format!("unknown permission decision {other:?}")),
                }
                Ok(json!({"run":id,"permission":decision,"applied":true}))
            }
            "run.remove" => {
                let id = number_of(value, "run")?;
                let state = self
                    .runs
                    .runs
                    .iter()
                    .find(|run| run.id == id)
                    .map(|run| run.state)
                    .ok_or("unknown run")?;
                if state == kaos_core::run_model::State::Running {
                    return Err("stop a running run before removing it".into());
                }
                crate::Confirmation::ask(
                    &mut self.confirmation,
                    "REMOVE RUN?",
                    format!("Remove run #{id} and its retained history?"),
                    move |app| {
                        app.runs.selected = Some(id);
                        app.runs.remove_selected();
                    },
                );
                Ok(json!({"run":id,"status":"awaiting_confirmation"}))
            }
            "run.export" => {
                let id = number_of(value, "run")?;
                let path = self.resolve_path(&text_of(value, "path")?);
                self.runs.export_run(id, &path)?;
                Ok(json!({"run":id,"exported":path}))
            }
            "run.import" => {
                let path = self.resolve_path(&text_of(value, "path")?);
                let id = self.runs.import_run(&path)?;
                Ok(json!({"run":id,"imported":path}))
            }
            "run.view" => {
                let id = number_of(value, "run")?;
                if !self.runs.runs.iter().any(|run| run.id == id) {
                    return Err("unknown run".into());
                }
                self.runs.selected = Some(id);
                match value["view"].as_str().unwrap_or("details") {
                    "details" => {
                        let existing = self.tabs.iter().find_map(|tab| {
                            matches!(tab.content, Pane::Run(open) if open == id).then_some(tab.id)
                        });
                        if let Some(tab) = existing {
                            self.tabs.select(tab);
                        } else {
                            self.tabs.open(format!("run #{id}"), Pane::Run(id));
                        }
                    }
                    "chat" => self.open_run_chat(id),
                    "generation" => self.open_generation(),
                    "runs" => self.open_runs(),
                    other => return Err(format!("unknown run view {other:?}")),
                }
                Ok(json!({"run":id,"tab":self.tabs.active_id().map(|tab| tab.0)}))
            }
            "action.start" => {
                self.actions.kind = match text_of(value, "kind")?.as_str() {
                    "chat" => crate::actions::Kind::Chat,
                    "code" => crate::actions::Kind::Code,
                    "cast" => crate::actions::Kind::Cast,
                    "conclave" => crate::actions::Kind::Conclave,
                    "scry" => crate::actions::Kind::Scry,
                    "roster" => crate::actions::Kind::Roster,
                    "egregore" => crate::actions::Kind::Egregore,
                    "models" => crate::actions::Kind::Models,
                    "auth-status" => crate::actions::Kind::AuthStatus,
                    "auth-set" => crate::actions::Kind::AuthSet,
                    "auth-forget" => crate::actions::Kind::AuthForget,
                    "help" => crate::actions::Kind::Help,
                    other => return Err(format!("unknown action kind {other:?}")),
                };
                self.actions.intent = value["intent"].as_str().unwrap_or_default().to_string();
                self.actions.path = value["path"].as_str().unwrap_or_default().to_string();
                self.actions.gate = value["gate"].as_str().unwrap_or_default().to_string();
                self.actions.quorum = value["quorum"]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(1)
                    .clamp(1, 64);
                self.actions.lane = match value["lane"].as_str().unwrap_or("serial") {
                    "serial" | "sequence" => Lane::Serial,
                    "parallel" => Lane::Parallel,
                    other => return Err(format!("unknown action lane {other:?}")),
                };
                self.actions.tools = match value["tools"].as_str().unwrap_or("ask") {
                    "ask" => crate::actions::ToolAccess::Ask,
                    "edits" | "edits-only" => crate::actions::ToolAccess::EditsOnly,
                    "shell" | "full" => crate::actions::ToolAccess::Shell,
                    other => return Err(format!("unknown tool authority {other:?}")),
                };
                if let Some(provider) = value["provider"].as_str() {
                    self.actions.provider = provider.to_string();
                }
                if let Some(secret) = value["secret"].as_str() {
                    self.actions.secret = secret.to_string();
                }
                if self.actions.kind == crate::actions::Kind::AuthForget {
                    let provider = self.actions.provider.trim().to_string();
                    if provider.is_empty() {
                        return Err("provider is required".into());
                    }
                    crate::Confirmation::ask(
                        &mut self.confirmation,
                        "Forget credential?",
                        format!("Delete the saved credential for {provider}?"),
                        move |app| {
                            let previous = std::mem::replace(&mut app.actions.provider, provider);
                            app.actions.submit_auth(crate::actions::Kind::AuthForget);
                            app.actions.provider = previous;
                        },
                    );
                    return Ok(json!({"status":"awaiting_confirmation"}));
                }
                let id = if matches!(
                    self.actions.kind,
                    crate::actions::Kind::AuthStatus | crate::actions::Kind::AuthSet
                ) {
                    self.actions.submit_auth(self.actions.kind)
                } else {
                    self.actions.submit_current(&self.cwd)
                }
                .ok_or_else(|| {
                    self.actions
                        .notice
                        .clone()
                        .unwrap_or("action was not started".into())
                })?;
                let task = self
                    .actions
                    .tasks
                    .iter()
                    .find(|task| task.id == id)
                    .unwrap();
                Ok(json!({"action":id,"state":task.state.label(false)}))
            }
            "action.read" => {
                let id = number_of(value, "action")?;
                let task = self
                    .actions
                    .tasks
                    .iter()
                    .find(|task| task.id == id)
                    .ok_or("unknown action")?;
                Ok(json!({
                    "action":id,"label":task.label,"state":task.state.label(false),
                    "elapsed":task.timer(),"session":task.session(),
                    "output":task.output.iter().cloned().collect::<Vec<_>>()
                }))
            }
            "action.control" => {
                let id = value["id"]
                    .as_u64()
                    .or_else(|| value["task"].as_u64())
                    .ok_or("missing numeric id")?;
                if !self.actions.tasks.iter().any(|task| task.id == id) {
                    return Err("unknown action".into());
                }
                self.actions.selected = Some(id);
                let control = value["control"]
                    .as_str()
                    .or_else(|| value["action"].as_str())
                    .map(str::trim)
                    .filter(|action| !action.is_empty())
                    .ok_or("missing control action")?;
                match control {
                    "stop" => {
                        let terminal = self
                            .actions
                            .tasks
                            .iter()
                            .find(|task| task.id == id)
                            .is_none_or(|task| task.state.terminal());
                        if terminal {
                            return Err("that action has already ended".into());
                        }
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Cancel task?",
                            format!(
                                "Cancel task #{id} and stop its active model and tool processes?"
                            ),
                            move |app| {
                                app.actions.selected = Some(id);
                                app.actions.cancel_selected(&app.cwd);
                            },
                        );
                        return Ok(json!({"action":id,"status":"awaiting_confirmation"}));
                    }
                    "remove" => {
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Remove task?",
                            format!("Remove task #{id} and its output?"),
                            move |app| {
                                app.actions.selected = Some(id);
                                app.actions.remove_selected();
                            },
                        );
                        return Ok(json!({"action":id,"status":"awaiting_confirmation"}));
                    }
                    "allow-edits" => self
                        .actions
                        .grant_selected(crate::actions::ToolAccess::EditsOnly, &self.cwd),
                    "allow-shell" => self
                        .actions
                        .grant_selected(crate::actions::ToolAccess::Shell, &self.cwd),
                    other => return Err(format!("unknown action control {other:?}")),
                }
                Ok(json!({"action":id,"applied":true}))
            }
            "action.message" => {
                let id = number_of(value, "action")?;
                let message = text_of(value, "message")?;
                let session = self
                    .actions
                    .tasks
                    .iter()
                    .find(|task| task.id == id)
                    .and_then(crate::actions::Task::session)
                    .ok_or("that action is not a live conversation")?;
                if !self.actions.say_to_session(session, &message) {
                    return Err("the action is not listening for messages".into());
                }
                Ok(json!({"action":id,"delivered":true}))
            }
            "process.control" => {
                let process = text_of(value, "process")?;
                match text_of(value, "action")?.as_str() {
                    "pause" => kaos_core::processes::pause(&process)?,
                    "resume" => kaos_core::processes::resume(&process)?,
                    "stop" => {
                        if kaos_core::processes::get(&process).is_none() {
                            return Err("unknown process".into());
                        }
                        let target = process.clone();
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Stop process?",
                            format!("Stop process {target} and everything it started?"),
                            move |app| {
                                if let Err(error) = kaos_core::processes::stop(&target) {
                                    app.notice = Some(error);
                                }
                            },
                        );
                        return Ok(json!({"process":process,"status":"awaiting_confirmation"}));
                    }
                    "forget" => {
                        if kaos_core::processes::get(&process).is_none() {
                            return Err("unknown process".into());
                        }
                        let target = process.clone();
                        crate::Confirmation::ask(
                            &mut self.confirmation,
                            "Forget process?",
                            format!("Permanently delete process {target} and its output?"),
                            move |app| {
                                if let Err(error) = kaos_core::processes::forget(&target) {
                                    app.notice = Some(error);
                                } else if app.process_pane_mut().selected.as_deref()
                                    == Some(target.as_str())
                                {
                                    app.process_pane_mut().selected = None;
                                }
                            },
                        );
                        return Ok(json!({"process":process,"status":"awaiting_confirmation"}));
                    }
                    other => return Err(format!("unknown process control {other:?}")),
                }
                Ok(json!({"process":process,"applied":true}))
            }
            "process.read" => {
                let process = text_of(value, "process")?;
                let record = kaos_core::processes::get(&process).ok_or("unknown process")?;
                let lines = value["lines"]
                    .as_u64()
                    .and_then(|lines| usize::try_from(lines).ok())
                    .unwrap_or(400)
                    .clamp(1, 10_000);
                Ok(json!({
                    "process":record.id,"pid":record.pid,"label":record.label,
                    "state":record.state().label(),"paused":record.paused(),
                    "age_seconds":record.age(),"cwd":record.cwd,"argv":record.argv,
                    "log":record.log(),"output":record.tail(lines)
                }))
            }
            "process.reap" => {
                crate::Confirmation::ask(
                    &mut self.confirmation,
                    "Reap ended processes?",
                    "Permanently delete every ended process record and its logs? Runs will no longer be able to display that output.",
                    |app| {
                        let count = kaos_core::processes::reap();
                        app.notice = Some(format!("reaped {count} ended process record(s)"));
                    },
                );
                Ok(json!({"status":"awaiting_confirmation"}))
            }
            "settings.list" => {
                let values = kaos_core::config::values().map_err(|error| error.to_string())?;
                let settings = kaos_core::config::CONFIG_DOCS
                    .iter()
                    .map(|doc| {
                        let value = values
                            .get(doc.key)
                            .cloned()
                            .or_else(|| kaos_core::config::default_value(doc.key))
                            .unwrap_or_default();
                        json!({
                            "key":doc.key,"value":value,"kind":doc.kind.label(),
                            "summary":doc.summary,"details":doc.details,"example":doc.example
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"path":kaos_core::config::path(),"settings":settings}))
            }
            "settings.get" => {
                let key = text_of(value, "key")?;
                let doc = kaos_core::config::CONFIG_DOCS
                    .iter()
                    .find(|doc| doc.key == key)
                    .ok_or_else(|| format!("unknown setting {key:?}"))?;
                let current = kaos_core::config::values()
                    .map_err(|error| error.to_string())?
                    .get(&key)
                    .cloned()
                    .or_else(|| kaos_core::config::default_value(&key))
                    .unwrap_or_default();
                Ok(json!({
                    "key":key,"value":current,"kind":doc.kind.label(),
                    "summary":doc.summary,"details":doc.details,"example":doc.example
                }))
            }
            "settings.set" => {
                let key = text_of(value, "key")?;
                let setting = value["value"]
                    .as_str()
                    .ok_or("missing setting value")?
                    .to_string();
                if !kaos_core::config::CONFIG_KEYS.contains(&key.as_str()) {
                    return Err(format!("unknown setting {key:?}"));
                }
                if setting.contains(['\n', '\r']) {
                    return Err("settings must contain one single-line value".into());
                }
                let path = match key.as_str() {
                    "KAOS_ALLOW_SUDO" => {
                        kaos_agent::inference::set_multiverse_sudo_allowed(bool_value(&setting)?)?;
                        kaos_core::config::path()
                    }
                    "KAOS_FULL_MACHINE_ACCESS" => {
                        kaos_agent::inference::set_full_machine_access(bool_value(&setting)?)?;
                        kaos_core::config::path()
                    }
                    "KAOS_SEQUENTIAL" => {
                        let on = bool_value(&setting)?;
                        kaos_agent::inference::set_sequential(on)?;
                        let root = kaos_universe::root::Root::active();
                        self.reconcile_sequencer(
                            &root.god_store(),
                            &root,
                            &kaos_agent::provider::global_model(),
                        )?;
                        kaos_core::config::path()
                    }
                    "KAOS_MODEL" => {
                        self.set_global_model(&setting)?;
                        kaos_core::config::path()
                    }
                    "KAOS_VOICE_MUTE" => {
                        self.set_muted(bool_value(&setting)?);
                        kaos_core::config::path()
                    }
                    _ => {
                        let path = kaos_core::config::set_value(&key, &setting)?;
                        crate::settings::SettingsPane::apply_runtime_value(&key, &setting)?;
                        path
                    }
                };
                for tab in self.tabs.iter_mut() {
                    if let Pane::Settings(pane) = &mut tab.content {
                        pane.reflect_saved_value(&key, &setting);
                    }
                }
                Ok(json!({"path":path,"key":key,"value":setting,"applied":true}))
            }
            "tab.read" => {
                let id = kaos_core::tabs::TabId(
                    u32::try_from(number_of(value, "tab")?).map_err(|_| "tab id out of range")?,
                );
                let pane = self.tabs.get(id).ok_or("unknown tab")?;
                let content = match pane {
                    Pane::Source(pane) => pane.editor.source().to_string(),
                    Pane::Mandala(doc) => doc.mandala.to_rebis().map_err(|e| e.to_string())?,
                    Pane::Chat(chat) => chat.session.encode(),
                    _ => return Err("that tab has no textual document".into()),
                };
                Ok(json!({"tab":id.0,"kind":pane_kind(pane),"content":content}))
            }
            "tab.save" => {
                let id = kaos_core::tabs::TabId(
                    u32::try_from(number_of(value, "tab")?).map_err(|_| "tab id out of range")?,
                );
                let pane = self.tabs.get_mut(id).ok_or("unknown tab")?;
                let Pane::Source(pane) = pane else {
                    return Err("only Source tabs save files".into());
                };
                let path = value["path"]
                    .as_str()
                    .filter(|path| !path.trim().is_empty())
                    .unwrap_or(&pane.file_path);
                if path.trim().is_empty() {
                    return Err("tab.save needs a path for an unnamed Source tab".into());
                }
                let path = std::path::PathBuf::from(path);
                std::fs::write(&path, pane.editor.source())
                    .map_err(|error| format!("could not save {}: {error}", path.display()))?;
                pane.editor.mark_clean();
                pane.file_path = path.display().to_string();
                Ok(json!({"tab":id.0,"saved":path}))
            }
            _ => self.apply_app_operation(ctx, value),
        }
    }

    /// A new Source tab holding the file.
    fn open_path_in_source(&mut self, path: &std::path::Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let title = path
            .file_name()
            .map_or_else(|| "source".into(), |n| n.to_string_lossy().into_owned());
        self.tabs.open(
            title,
            Pane::Source(crate::SourcePane {
                file_path: path.display().to_string(),
                ..crate::SourcePane::with_text(text)
            }),
        );
        Ok(())
    }

    /// What the window shows and is set to, for `kaos app state`.
    pub(crate) fn app_state(&self) -> Value {
        self.window_snapshot(false)
    }

    fn window_snapshot(&self, compact: bool) -> Value {
        let active = self.tabs.active_id();
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|tab| {
                let mut info = json!({
                    "id": tab.id.0,
                    "title": tab.title,
                    "kind": pane_kind(&tab.content),
                    "active": Some(tab.id) == active,
                });
                if compact { return info; }
                let state = match &tab.content {
                    Pane::Chat(chat) => json!({
                        "session":chat.session.id,"turns":chat.session.turns.len(),
                        "model":chat.session.model,"busy":self.actions.session_active(&chat.session.id),
                        "queued":chat.queued,"background":chat.background,"auto":chat.auto,
                        "knowledge":chat.session.knowledge,
                        "authority":chat.authority.map(kaos_core::authority::Authority::label),
                        "awaiting_authority":chat.authority.is_none() && chat.pending.is_some()
                    }),
                    Pane::Source(pane) => json!({
                        "path":pane.file_path,"dirty":pane.has_unsaved_work(),
                        "bytes":pane.editor.source().len(),"search":pane.search
                    }),
                    Pane::Ink(pane) => json!({
                        "name":pane.name,"marks":pane.sigil.strokes.len(),
                        "undo":pane.undone.len(),"stack":pane.stack.pictures.len(),
                        "pen":pane.pen.max(1.0),"scaffold":pane.scaffold
                    }),
                    Pane::Automata(pane) => json!({
                        "origin":pane.origin,"run":pane.run,"running":pane.running,
                        "interval":pane.interval,"generation":pane.machine.generation,
                        "cells":pane.machine.cells.len(),"prompts":pane.machine.prompts_seen,
                        "answers":pane.machine.answers_seen,"entropy":pane.machine.entropy
                    }),
                    Pane::Music(pane) => json!({
                        "origin":pane.origin,"from":pane.from.map(|tab|tab.0),
                        "looping":pane.looping,"loaded":pane.desk.loaded(),
                        "notes":pane.desk.score.notes.len(),"seconds":pane.desk.score.seconds,
                        "message":pane.desk.message
                    }),
                    #[cfg(feature = "browser")]
                    Pane::Web(pane) => json!({
                        "input":pane.input,"what":pane.what,
                        "installing":pane.installing.is_some(),
                        "renderer_ready":kaos_browser::ready()
                    }),
                    _ => Value::Null,
                };
                info["state"] = state;
                info
            })
            .collect();
        let mut state = json!({
            "pid": std::process::id(),
            "window_hidden": self.window_hidden,
            "cwd": self.cwd.display().to_string(),
            "model": if self.runs.model.trim().is_empty() { crate::runs::configured_model() } else { self.runs.model.clone() },
            "theme": if self.ink.dark() { "dark" } else { "light" },
            "sequential": kaos_agent::inference::sequential(),
            "sudo": kaos_agent::inference::multiverse_sudo_allowed(),
            "full_machine_access": kaos_agent::inference::full_machine_access(),
            "muted": self.muted(),
            "tabs": tabs,
            "runs_active": self.runs.active_count(),
            "actions_active": self.actions.active_count(),
            "confirmation_pending": self.app_confirmation_pending(),
            "launch_review_pending": self.pending_run.is_some(),
            "authority_pending": self.tabs.iter().any(|tab| matches!(&tab.content, Pane::Chat(chat) if chat.authority.is_none() && chat.pending.is_some())),
            "notice": self.notice,
            "places": PLACES,
        });
        if compact {
            return state;
        }
        let runs: Vec<Value> = self
            .runs
            .runs
            .iter()
            .rev()
            .take(12)
            .map(|run| json!({"id": run.id, "state": format!("{:?}", run.state), "paused":run.paused, "label": crate::home::run_label(run)}))
            .collect();
        let actions: Vec<Value> = self
            .actions
            .tasks
            .iter()
            .rev()
            .take(12)
            .map(|task| json!({"id":task.id,"label":task.label,"state":task.state.label(false),"elapsed":task.timer()}))
            .collect();
        let (abraxas_active, abraxas_queue, multiverse) =
            self.abraxas
                .as_deref()
                .map_or((false, Vec::new(), Value::Null), |studio| {
                    (
                        studio.active_count() > 0,
                        studio.queued_state(),
                        studio.app_state(),
                    )
                });
        let processes: Vec<Value> = kaos_core::processes::list()
            .into_iter()
            .map(|process| {
                json!({
                    "id":process.id,"pid":process.pid,"label":process.label,
                    "state":process.state().label(),"paused":process.paused(),
                    "age_seconds":process.age(),"cwd":process.cwd,"argv":process.argv
                })
            })
            .collect();
        state["runs"] = Value::Array(runs);
        state["actions"] = Value::Array(actions);
        state["processes"] = Value::Array(processes);
        state["abraxas"] = json!({"active":abraxas_active,"queued":abraxas_queue});
        state["multiverse"] = multiverse;
        state
    }
}

#[cfg(not(feature = "browser"))]
const PLACES: &[&str] = &[
    "home",
    "inbox",
    "chat",
    "multiverse",
    "loom",
    "runs",
    "actions",
    "processes",
    "settings",
    "mandala",
    "source",
    "sigils",
    "drawn",
    "generation",
    "sound",
    "god",
    "fork",
];

#[cfg(feature = "browser")]
const PLACES: &[&str] = &[
    "home",
    "inbox",
    "chat",
    "multiverse",
    "loom",
    "runs",
    "actions",
    "processes",
    "settings",
    "mandala",
    "source",
    "sigils",
    "drawn",
    "generation",
    "sound",
    "web",
    // Canonical place name.
    "god",
    "fork",
];

fn place_named(name: &str) -> Result<Place, String> {
    Ok(match name.to_lowercase().as_str() {
        "home" => Place::Home,
        "inbox" | "attention" => Place::Inbox,
        "chat" => Place::Chat,
        "multiverse" | "pleroma" | "universe" => Place::Multiverse,
        "god" | "archon" | "abraxas" => Place::God,
        "loom" | "daw" => Place::Loom,
        "runs" => Place::Runs,
        "actions" => Place::Actions,
        "processes" => Place::Processes,
        "settings" => Place::Settings,
        "plugins" => Place::Plugins,
        "mandala" => Place::Mandala,
        "source" => Place::Source,
        "sigils" => Place::Sigils,
        "drawn" | "ink" => Place::Drawn,
        "generation" | "automata" => Place::Generation,
        "sound" | "music" => Place::Sound,
        #[cfg(feature = "browser")]
        "web" | "browser" => Place::Web,
        "fork" => Place::Fork,
        other => {
            return Err(format!(
                "no place {other:?}; places are {}",
                PLACES.join(", ")
            ))
        }
    })
}

/// Operations and tab routes share one canonical vocabulary.
/// User data such as message text is left alone.
pub(crate) fn canonicalize_op(value: &Value) -> Value {
    let mut value = value.clone();
    if value["op"].as_str() == Some("tab.open") {
        if value["kind"].as_str() == Some("cosmos") {
            value["kind"] = json!("multiverse");
        }
    }
    value
}

fn command_named(name: &str) -> Result<Command, String> {
    Ok(match name.trim().to_lowercase().as_str() {
        "new-chat" => Command::NewChat,
        "new-mandala" => Command::NewMandala,
        "new-source" => Command::NewSource,
        "new-sigils" => Command::New(Place::Sigils),
        "new-drawn" => Command::New(Place::Drawn),
        "new-generation" => Command::New(Place::Generation),
        "new-sound" => Command::New(Place::Sound),
        "genesis" => Command::Genesis,
        "tab-next" => Command::NextTab,
        "tab-previous" | "tab-prev" => Command::PreviousTab,
        "tab-close" => Command::CloseTab,
        "tab-float" => Command::FloatTab,
        "tab-tear" => Command::TearTab,
        "layout-together" => Command::LayoutTogether,
        "layout-columns" => Command::LayoutColumns,
        "layout-rows" => Command::LayoutRows,
        "layout-spiral" => Command::LayoutSpiral,
        "layout-reset" => Command::LayoutReset,
        "theme-toggle" => Command::ToggleTheme,
        "chroma-toggle" => Command::ToggleChroma,
        "rail-toggle" => Command::ToggleRail,
        "change-directory" => Command::ChangeDirectory,
        "stop-all" => Command::StopAll,
        other => return Err(format!("no app command {other:?}; inspect `kaos app api`")),
    })
}

fn api_document() -> Value {
    let arguments: serde_json::Map<String, Value> = [
        ("plugin.list", json!({"scope":"optional project (default) or global"})),
        ("plugin.source", json!({"scope":"optional project (default) or global", "name": "installed ID"})),
        ("plugin.check", json!({"scope":"optional project (default) or global", "source": "Scheme manifest"})),
        ("plugin.try", json!({"scope":"optional project (default) or global", "source": "Scheme manifest", "hook": "name", "args": "string array"})),
        ("plugin.install", json!({"scope":"optional project (default) or global", "source": "reviewed Scheme manifest"})),
        ("plugin.update", json!({"scope":"optional project (default) or global", "source": "replacement Scheme manifest with same name"})),
        ("plugin.enable", json!({"scope":"optional project (default) or global", "name": "installed ID"})),
        ("plugin.disable", json!({"scope":"optional project (default) or global", "name": "installed ID"})),
        ("plugin.run", json!({"scope":"optional project (default) or global", "name": "installed ID", "hook": "name", "args": "string array"})),
        ("plugin.settings", json!({"scope":"optional project (default) or global", "name": "installed ID"})),
        ("plugin.configure", json!({"scope":"optional project (default) or global", "name": "installed ID", "values": "string map replacing overrides"})),
        ("agent.spawn", json!({"task":"string","name":"optional string","role":"worker|manager|program","model":"optional provider:model","peers":"optional agent id array"})),
        ("agent.message", json!({"agent":"id","message":"string","reply_to":"optional message id"})),
        ("agent.control", json!({"agent":"id","action":"pause|resume|stop|retry"})),
        ("agent.connect", json!({"from":"agent id","to":"agent id"})),
        ("agent.model", json!({"agent":"id","model":"provider:model"})),
        ("agent.delete", json!({"agent":"id","approval":"opens a confirmation"})),
        ("agent.turn", json!({"agent":"id","message":"string","model":"optional provider:model"})),
        ("attention.post", json!({"kind":"question|help|review","title":"short title","message":"exact question or decision needed","priority":"urgent|high|normal|low (default normal)","input_required_reason":"required: what only the person can provide and why existing instructions or tools cannot resolve it","key":"optional stable key to avoid duplicates"})),
        ("attention.list", json!({})),
        ("attention.update", json!({"id":"existing inbox item id","revision":"current item revision from attention.list","message":"optional response or next question in this thread","status":"open|attending|working|done; reopening requires a new question and input_required_reason","priority":"optional urgent|high|normal|low","input_required_reason":"required when requesting further human input"})),
        ("abraxas.message", json!({"message":"string","kind":"optional update|question|request|completion"})),
        ("window.show", json!({})),
        ("window.hide", json!({"requires":"Keep working when closed enabled"})),
        ("multiverse.state", json!({})),
        ("multiverse.agents", json!({"status":"all|working|failed|held|queued|waiting","god":"optional God id","offset":"zero-based, default 0","limit":"1 to 32, default 12","spot":"open a returned spot with do=multiverse"})),
        ("multiverse.control", json!({"action":"open|model|background|keep_working|auto_accept|sequence|resume|pause|pushback|dismiss|stop|stop_abraxas","multiverse":"selector for open/sequence/resume/pause; empty means the open one","resume":"unpauses the multiverse, keeps it running (background when open, else sequential), restarts its host and Abraxas follow-ups","pause":"pauses it and stops its hosts; queued work waits","model":"selector for model; empty follows the global model","on":"boolean for background/keep_working/auto_accept/sequence","message":"revision direction for pushback","approval":"stop opens the visible Multiverse confirmation and leaves Abraxas running; stop_abraxas stops only Abraxas's turn and queue; rite approval is deliberately UI-only"})),
        ("chat.send", json!({"tab":"optional chat tab id; active chat by default","message":"string"})),
        ("chat.resume", json!({"session":"saved session id"})),
        ("chat.control", json!({"tab":"optional chat tab id","action":"stop|clear-queue|request-authority|auto|background|knowledge|model","on":"boolean for toggles","model":"selector for model"})),
        ("chat.delete", json!({"session":"saved session id","approval":"opens a confirmation"})),
        ("program.write", json!({"title":"string","source":"Rebis source","program":"optional existing program id"})),
        ("program.run", json!({"program":"program id","revision":"optional revision","model":"optional selector"})),
        ("run.start", json!({"source":"Rebis source","model":"optional selector","input":"optional string","mode":"optional dry|direct|chaos","lane":"optional serial|parallel"})),
        ("run.retry", json!({"run":"id","model":"optional selector"})),
        ("run.control", json!({"run":"id","action":"pause|resume|stop","model":"optional selector used on resume","approval":"stop opens a confirmation"})),
        ("run.read", json!({"run":"id"})),
        ("run.permission", json!({"run":"id","decision":"allow-once|allow-session|deny","approval":"deny opens a confirmation"})),
        ("run.remove", json!({"run":"id","approval":"opens a confirmation"})),
        ("run.export", json!({"run":"id","path":"destination .rebisrun path"})),
        ("run.import", json!({"path":"source .rebisrun path"})),
        ("run.view", json!({"run":"id","view":"details|chat|generation|runs"})),
        ("run.input", json!({"run":"id","value":"string"})),
        ("run.fork", json!({"run":"id","left":"boolean"})),
        ("action.start", json!({"kind":"chat|code|cast|conclave|scry|roster|egregore|models|auth-status|auth-set|auth-forget|help","intent":"optional string","path":"optional path","gate":"optional string","quorum":"optional 1..64","lane":"serial|parallel","tools":"ask|edits|shell","provider":"optional name","secret":"optional credential"})),
        ("action.read", json!({"action":"task id"})),
        ("action.control", json!({"id":"task id","control":"stop|remove|allow-edits|allow-shell","approval":"stop and remove open a confirmation"})),
        ("action.message", json!({"action":"task id","message":"string"})),
        ("process.read", json!({"process":"registry id","lines":"optional tail line limit, default 400"})),
        ("process.control", json!({"process":"registry id","action":"pause|resume|stop|forget","approval":"stop and forget open a confirmation"})),
        ("process.reap", json!({"approval":"opens a confirmation"})),
        ("tab.open", json!({"kind":"home|inbox|god|multiverse|loom|source|mandala|chat|drawn|generation|sound|runs|run|settings|sigils|processes|actions|system|fork|web (when built)","source":"optional source for source/mandala/generation/sound","run":"required id for run"})),
        ("tab.select", json!({"tab":"id"})),
        ("tab.close", json!({"tab":"id","approval":"opens a confirmation when work is unsaved"})),
        ("tab.source", json!({"tab":"source or mandala tab id","source":"string"})),
        ("tab.read", json!({"tab":"source, mandala or chat tab id"})),
        ("tab.save", json!({"tab":"source tab id","path":"required for unnamed buffers"})),
        ("source.control", json!({"tab":"optional Source tab id","action":"format|run|mandala|generation|sound|search|projection","query":"search text","projection":"editor|tree|mandala"})),
        ("mandala.control", json!({"tab":"optional mandala tab id","action":"undo|redo|clear|fit|mode|run|source|generation|sound|export-pdf|reset-spatial","mode":"planar|spatial","path":"destination for export-pdf","approval":"clear and reset-spatial open confirmations"})),
        ("sigil.list", json!({"query":"optional case-insensitive name search"})),
        ("sigil.read", json!({"name":"personal, collection or std sigil name"})),
        ("sigil.save", json!({"name":"personal sigil name","source":"valid Rebis source"})),
        ("sigil.delete", json!({"name":"personal sigil name","approval":"opens a confirmation"})),
        ("sigil.open", json!({"name":"sigil name","view":"source|mandala|chat"})),
        ("drawn.state", json!({"tab":"optional drawn tab id"})),
        ("drawn.control", json!({"tab":"optional drawn tab id","action":"stroke|set|undo|redo|erase|commit|wall-stack|wall-open|wall-forget|stack-remove|stack-clear|ask|export-png","points":"[[x,y],...] for stroke","width":"optional stroke width","name":"wall name","retention":"keep|lose for commit","index":"zero-based stack index","path":"export destination","approval":"erase, lose, replacement, forget and stack removal/clear open confirmations"})),
        ("generation.state", json!({"tab":"optional generation tab id"})),
        ("generation.control", json!({"tab":"optional generation tab id","action":"play|pause|toggle|step|speed","interval":"0.02..1.0 seconds for speed"})),
        ("sound.state", json!({"tab":"optional sound tab id"})),
        ("sound.control", json!({"tab":"optional sound tab id","action":"play|stop|loop|tune|reread|export","on":"boolean for loop","root_hz":"40..880","pace":"0.03..1.0","partials":"1..6","octaves":"1..6","timbre":"sine|triangle|saw|square","path":"WAV export destination"})),
        #[cfg(feature = "browser")]
        ("web.state", json!({"tab":"optional web tab id"})),
        #[cfg(feature = "browser")]
        ("web.control", json!({"tab":"optional web tab id","action":"read|search|crawl|watch|install|uninstall","input":"URL or query","limit":"search result limit","pages":"crawl page limit","depth":"crawl depth","on":"boolean for watch","approval":"uninstall opens a confirmation"})),
        ("settings.list", json!({})),
        ("settings.get", json!({"key":"configuration key"})),
        ("settings.set", json!({"key":"configuration key","value":"single-line string; live switches apply immediately"})),
        ("context.list", json!({"path":"optional context path"})),
        ("context.read", json!({"path":"context file path"})),
        ("context.search", json!({"query":"string"})),
        ("context.select", json!({"path":"context file path","branch":"child-index array"})),
        ("god.list", json!({"workspace":"optional God id, name or absolute root; omitted lists every God with id, name, workspace, open state and pending mail"})),
        ("god.message", json!({"god":"id or name","message":"string"})),
        ("god.queue", json!({"workspace":"God id, name or path","agents":"optional array of agent ids or names; omitted means all agents","count":"optional positive batch size; omitted means all currently queued items, 1 means next item","effect":"one batch per agent in its next turn; holds, pauses and launch review remain in force; hosted workspaces receive a durable request"})),
        ("god.queue.drop", json!({"workspace":"God id, name or path","agents":"optional array of agent ids or names; omitted means all agents","keep":"optional \"all\", \"first N\", \"rest N\" or \"none\"; omitted means none","effect":"removes queued tasks at once, in every selected agent's next turn window; holds, pauses and launch review remain in force; hosted workspaces receive a durable request"})),
        ("god.queue.remake", json!({"workspace":"God id, name or path","agents":"optional array of agent ids or names; omitted means all agents","items":"array of task strings replacing each selected agent's queue, in order","effect":"empties then refills the queue at once; holds, pauses and launch review remain in force; hosted workspaces receive a durable request"})),
        ("god.create", json!({"name":"string","objective":"optional string"})),
        ("universe.state", json!({"tab":"optional Universe tab id"})),
        ("universe.plan", json!({"source":"Rebis ritual"})),
        ("universe.cast", json!({"source":"Rebis ritual","approval":"waits in the Universe section unless its explicit Auto switch is on"})),
        ("universe.decree", json!({"name":"string","text":"law text"})),
        ("universe.remember", json!({"subject":"string","verb":"string","object":"optional string","text":"optional string"})),
        ("universe.recall", json!({"query":"string"})),
    ]
    .into_iter()
    .map(|(operation, schema)| (operation.to_string(), schema))
    .collect();
    // Groups mirror the handlers that exist in this build: the browser-only web
    // surface is advertised only when its handlers are compiled in, so the
    // document never names an operation it cannot describe.
    let mut operations = serde_json::Map::new();
    for (group, listed) in [
        ("plugins", "plugin.list,plugin.source,plugin.check,plugin.try,plugin.install,plugin.update,plugin.enable,plugin.disable,plugin.run,plugin.settings,plugin.configure"),
        ("agents", "agent.spawn,agent.message,agent.control,agent.connect,agent.model,agent.delete,agent.turn"),
        ("window", "window.show,window.hide"),
        ("abraxas", "abraxas.message,attention.post,attention.update,attention.list"),
        ("multiverse", "multiverse.state,multiverse.agents,multiverse.control"),
        ("chats", "chat.send,chat.resume,chat.control,chat.delete"),
        ("programs", "program.write,program.run"),
        ("runs", "run.start,run.retry,run.read,run.control,run.permission,run.remove,run.input,run.fork,run.export,run.import,run.view"),
        ("actions", "action.start,action.read,action.control,action.message"),
        ("processes", "process.read,process.control,process.reap"),
        ("tabs", "tab.open,tab.select,tab.close,tab.source,tab.read,tab.save"),
        ("source", "source.control"),
        ("mandala", "mandala.control"),
        ("sigils", "sigil.list,sigil.read,sigil.save,sigil.delete,sigil.open"),
        ("drawn", "drawn.state,drawn.control"),
        ("generation", "generation.state,generation.control"),
        ("sound", "sound.state,sound.control"),
        #[cfg(feature = "browser")]
        ("web", "web.state,web.control"),
        ("settings", "settings.list,settings.get,settings.set"),
        ("context", "context.list,context.read,context.search,context.select"),
        ("gods", "god.list,god.message,god.create,god.queue,god.queue.drop,god.queue.remake"),
        ("universe", "universe.state,universe.plan,universe.cast,universe.decree,universe.remember,universe.recall"),
    ] {
        operations.insert(
            group.to_string(),
            Value::Array(listed.split(',').map(|op| Value::String(op.to_string())).collect()),
        );
    }
    json!({
        "version": 1,
        "transport": {
            "state": "kaos app state",
            "raw": "kaos app send '<JSON object>'",
            "structured": "kaos app call '<JSON operation>'"
        },
        "commands": [
            "new-chat","new-mandala","new-source","new-sigils","new-drawn",
            "new-generation","new-sound","genesis","tab-next","tab-previous",
            "tab-close","tab-float","tab-tear","layout-together","layout-columns",
            "layout-rows","layout-spiral","layout-reset","theme-toggle","chroma-toggle",
            "rail-toggle","change-directory","stop-all"
        ],
        "operations": operations,
        "arguments": arguments,
        "targeting": "Add `workspace` (open God id, name, or absolute root) to a God-scoped operation; otherwise the active/first open God is used.",
        "approval": "Operations use the same confirmation, launch-review and rite-approval rules as the corresponding UI action.",
        "controls": {
            "open":{"place":"see places in state"},"new":{"kind":"chat|mandala|source|sigils|drawn|generation|sound"},
            "tab":{"which":"next|previous|close|title"},"command":{"name":"see commands"},
            "file":{"path":"absolute path"},"run":{"path":"absolute program path for review"},
            "chat":{"message":"text"},"multiverse":{"spot":"MV/AEON/ARCHON/ANGEL"},
            "model":{"selector":"provider:model"},"cwd":{"path":"directory"},
            "theme":{"mode":"light|dark|toggle"},"layout":{"arrangement":"together|columns|rows|spiral|reset"},
            "sequential":{"on":"boolean"},"mute":{"on":"boolean"},"set":{"key":"setting","value":"text"},
            "queue":{"action":"list|start|remove|clear","index":"optional number"},"notify":{"text":"message"}
        },
        "app_commands": ["open","new","tab","file","run","ask","chat","multiverse","model","cwd","theme","layout","sequential","set","notify","queue","mute","stop-all","command","call","api"]
    })
}

/// `MV[/AEON[/ARCHON[/ANGEL]]]` as the body it names: the deepest given.
fn spot_named(path: &str) -> Option<crate::multiverse::tree::Spot> {
    use crate::multiverse::tree::Spot;
    use kaos_universe::simulation::Key;
    let parts: Vec<&str> = path
        .split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let multiverse = (*parts.first()?).to_string();
    Some(match parts.as_slice() {
        [_] => Spot::multiverse(&multiverse),
        [_, aeon] => Spot::at(&multiverse, Key::Universe((*aeon).into())),
        [_, _, archon] => Spot::at(&multiverse, Key::God((*archon).into())),
        [_, _, archon, angel, ..] => Spot::at(
            &multiverse,
            Key::Being((*archon).into(), angel.parse().ok()?),
        ),
        [] => return None,
    })
}

fn pane_kind(pane: &Pane) -> &'static str {
    match pane {
        Pane::Home(_) => "home",
        Pane::Inbox(_) => "inbox",
        Pane::Mandala(_) => "mandala",
        Pane::Chat(_) => "chat",
        Pane::God(_) => "god",
        Pane::System(_) => "system",
        Pane::Multiverse(studio) if studio.loom_app => "loom",
        Pane::Multiverse(_) => "multiverse",
        Pane::Ink(_) => "drawn",
        Pane::Sigils(_) => "sigils",
        Pane::Source(_) => "source",
        Pane::Settings(_) => "settings",
        Pane::Plugins(_) => "plugins",
        Pane::Automata(_) => "generation",
        Pane::Music(_) => "sound",
        Pane::Runs => "runs",
        Pane::Run(_) => "run",
        Pane::Fork => "fork",
        Pane::Processes(_) => "processes",
        Pane::Graph(_) => "graph",
        #[cfg(feature = "browser")]
        Pane::Web(_) => "web",
        Pane::Actions => "actions",
    }
}

fn chat_tab(editor: &Editor, value: &Value) -> Result<kaos_core::tabs::TabId, String> {
    tab_of_kind(editor, value, |pane| matches!(pane, Pane::Chat(_)), "chat")
}

fn source_tab(editor: &Editor, value: &Value) -> Result<kaos_core::tabs::TabId, String> {
    tab_of_kind(
        editor,
        value,
        |pane| matches!(pane, Pane::Source(_)),
        "Source editor",
    )
}

fn mandala_tab(editor: &Editor, value: &Value) -> Result<kaos_core::tabs::TabId, String> {
    tab_of_kind(
        editor,
        value,
        |pane| matches!(pane, Pane::Mandala(_)),
        "mandala",
    )
}

fn drawn_tab(editor: &Editor, value: &Value) -> Result<kaos_core::tabs::TabId, String> {
    tab_of_kind(
        editor,
        value,
        |pane| matches!(pane, Pane::Ink(_)),
        "drawn sigil",
    )
}

fn generation_tab(editor: &Editor, value: &Value) -> Result<kaos_core::tabs::TabId, String> {
    tab_of_kind(
        editor,
        value,
        |pane| matches!(pane, Pane::Automata(_)),
        "generation",
    )
}

fn sound_tab(editor: &Editor, value: &Value) -> Result<kaos_core::tabs::TabId, String> {
    tab_of_kind(
        editor,
        value,
        |pane| matches!(pane, Pane::Music(_)),
        "sound",
    )
}

#[cfg(feature = "browser")]
fn web_tab(editor: &Editor, value: &Value) -> Result<kaos_core::tabs::TabId, String> {
    tab_of_kind(editor, value, |pane| matches!(pane, Pane::Web(_)), "web")
}

fn tab_of_kind(
    editor: &Editor,
    value: &Value,
    accepts: impl Fn(&Pane) -> bool,
    kind: &str,
) -> Result<kaos_core::tabs::TabId, String> {
    if let Some(raw) = value["tab"].as_u64() {
        let id = kaos_core::tabs::TabId(u32::try_from(raw).map_err(|_| "tab id out of range")?);
        return editor
            .tabs
            .get(id)
            .filter(|pane| accepts(pane))
            .map(|_| id)
            .ok_or_else(|| format!("tab is not a {kind}"));
    }
    editor
        .tabs
        .active_id()
        .filter(|id| editor.tabs.get(*id).is_some_and(&accepts))
        .or_else(|| {
            editor
                .tabs
                .iter()
                .find(|tab| accepts(&tab.content))
                .map(|tab| tab.id)
        })
        .ok_or_else(|| format!("no {kind} tab is open"))
}

fn text_of(value: &Value, key: &str) -> Result<String, String> {
    value[key]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("missing {key}"))
}

fn bool_value(value: &str) -> Result<bool, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        other => Err(format!("expected a boolean, not {other:?}")),
    }
}

fn number_of(value: &Value, key: &str) -> Result<u64, String> {
    value[key]
        .as_u64()
        .ok_or_else(|| format!("missing numeric {key}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiverse_vocabulary_is_canonical() {
        assert_eq!(place_named("multiverse"), Ok(Place::Multiverse));
        assert_eq!(place_named("god"), Ok(Place::God));
        for (name, canonical) in [
            ("pleroma", Place::Multiverse),
            ("universe", Place::Multiverse),
            ("archon", Place::God),
            ("abraxas", Place::God),
        ] {
            assert_eq!(place_named(name), Ok(canonical), "{name}");
        }
        for place in PLACES {
            assert!(place_named(place).is_ok(), "{place}");
        }
        for canonical in [
            "multiverse.state",
            "multiverse.agents",
            "multiverse.control",
            "abraxas.message",
        ] {
            let value = canonicalize_op(&json!({"op":canonical}));
            assert_eq!(value["op"], json!(canonical), "{canonical}");
        }
        let value = canonicalize_op(&json!({"op":"tab.open","kind":"multiverse"}));
        assert_eq!(value["kind"], json!("multiverse"));
        let value = canonicalize_op(&json!({"op":"tab.open","kind":"cosmos"}));
        assert_eq!(value["kind"], json!("multiverse"));
        let value = canonicalize_op(&json!({"op":"tab.open","kind":"god"}));
        assert_eq!(value["kind"], json!("god"));
        let value = canonicalize_op(&json!({"op":"tab.open","kind":"chat"}));
        assert_eq!(value["kind"], json!("chat"));
    }

    #[test]
    fn places_and_bodies_are_named_as_the_help_says() {
        for place in PLACES {
            assert!(place_named(place).is_ok(), "{place}");
        }
        assert!(place_named("nowhere").is_err());
        use crate::multiverse::tree::Spot;
        use kaos_universe::simulation::Key;
        assert_eq!(spot_named("home"), Some(Spot::multiverse("home")));
        assert_eq!(
            spot_named("home/origin"),
            Some(Spot::at("home", Key::Universe("origin".into())))
        );
        assert_eq!(
            spot_named("home/origin/origin-0/3"),
            Some(Spot::at("home", Key::Being("origin-0".into(), 3)))
        );
        assert_eq!(spot_named(""), None);

        for command in [
            "new-chat",
            "new-mandala",
            "new-source",
            "new-sigils",
            "new-drawn",
            "new-generation",
            "new-sound",
        ] {
            assert!(command_named(command).is_ok(), "{command}");
        }
        let api = api_document();
        for operation in [
            "agent.spawn",
            "god.queue",
            "god.queue.drop",
            "god.queue.remake",
            "chat.send",
            "source.control",
            "drawn.control",
            "generation.control",
            "sound.control",
            "action.control",
            "process.control",
            "settings.list",
            "settings.get",
            "settings.set",
            "tab.close",
            "universe.cast",
        ] {
            assert!(
                api["arguments"][operation].is_object(),
                "{operation} has no discoverable argument schema"
            );
        }
    }

    /// Every operation the discovery document groups must also document its
    /// arguments, and every documented argument schema must be reachable from
    /// a group — otherwise `kaos app api` advertises operations nobody can
    /// find or call by schema (plan §12 discoverability).
    #[test]
    fn every_grouped_operation_has_an_argument_schema() {
        let api = api_document();
        let arguments = api["arguments"].as_object().expect("arguments object");
        let groups = api["operations"].as_object().expect("operations object");
        let mut grouped = std::collections::BTreeSet::new();
        for (group, operations) in groups {
            let operations = operations.as_array().expect(group);
            assert!(!operations.is_empty(), "group {group} is empty");
            for operation in operations {
                let operation = operation.as_str().expect("operation name");
                grouped.insert(operation.to_string());
                assert!(
                    arguments.contains_key(operation),
                    "{operation} is grouped under {group} but has no argument schema"
                );
            }
        }
        for operation in arguments.keys() {
            assert!(
                grouped.contains(operation),
                "{operation} documents arguments but is in no group"
            );
        }
        assert!(grouped.contains("window.show"));
        assert!(grouped.contains("window.hide"));
        assert!(arguments.contains_key("god.list"));
        assert!(arguments.contains_key("universe.state"));
    }

    /// The discovery document advertises the canonical place name `god`.
    #[test]
    fn advertised_places_are_canonical() {
        assert!(
            PLACES.contains(&"god"),
            "god must be advertised: {PLACES:?}"
        );
        assert!(PLACES.contains(&"multiverse"));
        assert_eq!(place_named("multiverse"), Ok(Place::Multiverse));
    }
}
