//! Durable launch queue, dispatched by user review or the workspace's Auto policy.
use super::*;
use kaos_core::run_model::{Access, Elevation, Lane};

#[derive(Default)]
pub(super) struct Recovery {
    attempts: usize,
    ready_at: Option<Instant>,
}
impl Recovery {
    pub(super) fn label(&self) -> String {
        format!(
            "Manager retry in {}s · attempt {}",
            self.ready_at.map_or(0, |at| at
                .saturating_duration_since(Instant::now())
                .as_secs()),
            self.attempts
        )
    }
    pub(super) fn pending(&self) -> bool {
        self.ready_at.is_some()
    }
    pub(super) fn status(&self) -> Value {
        json!({"attempts":self.attempts,"retry_in_seconds":self.ready_at.map(|at| at.saturating_duration_since(Instant::now()).as_secs())})
    }
}

#[derive(Clone)]
pub(super) struct Launch {
    pub(super) id: u64,
    pub(super) request: Value,
    pub(super) status: String,
    result: Value,
}

impl Launch {
    pub(super) fn saved(&self) -> Value {
        json!({"id":self.id,"request":self.request,"status":self.status,"result":self.result})
    }

    pub(super) fn restored(value: &Value) -> Result<Self, String> {
        let status = string(value, "status")?;
        if !value["request"].is_object() {
            return Err("invalid launch request".into());
        }
        RunSettings::read(&value["request"])?;
        if !matches!(
            value["request"]["op"].as_str(),
            Some("agent.turn" | "program.run" | "run.start" | "run.retry")
        ) {
            return Err("invalid saved launch operation".into());
        }
        if !matches!(
            status.as_str(),
            "pending" | "starting" | "started" | "cancelled" | "failed" | "interrupted"
        ) {
            return Err("invalid saved launch status".into());
        }
        Ok(Self {
            id: number(value, "id")?,
            request: value["request"].clone(),
            status: if status == "starting" {
                "interrupted".into()
            } else {
                status
            },
            result: value["result"].clone(),
        })
    }
}

/// The same catalogue, matching rules and keyboard completion as other tabs.
pub(super) fn model_field(ui: &mut egui::Ui, id: &str, model: &mut String, ink: Ink) -> bool {
    crate::completing_field(
        ui,
        id,
        model,
        &kaos_agent::provider::model_choices(),
        "type to search models",
        ink.faint,
    )
}

impl Workspace {
    pub(super) fn set_auto(&mut self, auto: bool) {
        if !self.owns() {
            self.notice = Some(self.needs_ownership("change Auto"));
            return;
        }
        self.auto = auto;
        if !auto {
            self.recovery = Recovery::default();
        }
        if auto {
            self.enabled = true;
            for prior in self.watched_runs.values_mut() {
                prior.clear();
            }
        }
        self.record("user", "God", if auto { "Auto enabled. Coordinate the objective without asking for launch approvals or user input." } else { "Auto disabled. New launches require review." }, "applied");
        if self.agents[&0].current.is_some() {
            let _ = self.enqueue(0, format!("The user changed workspace Auto to {auto}. Read workspace.json for the current launch policy."));
        }
        self.dirty = true;
    }

    pub(super) fn recover_manager(&mut self) {
        let manager = &self.agents[&0];
        if !self.auto
            || !self.enabled
            || self.branch_held(0)
            || manager.current.is_some()
            || !manager.queue.is_empty()
            || manager.status != "failed"
        {
            return;
        }
        if self.recovery.ready_at.is_none() {
            if !kaos_core::auto::may_heal_again(self.recovery.attempts) {
                return;
            }
            self.recovery.attempts = self.recovery.attempts.saturating_add(1);
            let delay = kaos_core::auto::backoff(self.recovery.attempts.min(32));
            self.recovery.ready_at = Some(Instant::now() + delay);
            self.record(
                "Auto",
                "God",
                &format!(
                    "Manager turn failed; retrying coordination in {} seconds.",
                    delay.as_secs()
                ),
                "scheduled",
            );
        }
        if self
            .recovery
            .ready_at
            .is_some_and(|at| Instant::now() >= at)
        {
            self.recovery.ready_at = None;
            let _ = self.enqueue(0, "The previous manager turn failed. Inspect agents/0/turns/ and control receipts to recover the objective and what already happened, then continue coordination. Do not duplicate acknowledged launches.".into());
        }
    }

    pub(super) fn dispatch_auto(&mut self, desk: &mut runs::Desk) -> Result<(), String> {
        // A hosted God's launches are its host's to dispatch.
        if !self.owns() {
            return Ok(());
        }
        let pending: Vec<_> = self
            .launches
            .iter()
            .filter(|l| {
                l.status == "pending"
                    && (l.request["op"] != "agent.turn"
                        || l.request["agent"]
                            .as_u64()
                            .and_then(|id| self.agents.get(&id))
                            .is_some_and(|a| !self.branch_held(a.id) && a.current.is_none()))
            })
            .map(|l| l.id)
            .take(32)
            .collect();
        if pending.is_empty() {
            return Ok(());
        }
        let decision = self.engine_decide(
            "launch",
            json!({"enabled":self.enabled && !self.branch_held(0),
            "auto":self.auto,"launches":pending}),
        )?;
        let pending: Vec<u64> =
            serde_json::from_value(decision.get("launches").cloned().unwrap_or(json!([])))
                .map_err(|e| e.to_string())?;
        for id in pending {
            let launch = self.launches.iter_mut().find(|l| l.id == id).unwrap();
            launch.request["auto"] = json!(true);
            // The receipt records failure and wakes God to revise the plan.
            let _ = self.finish_launch_as(id, true, desk, true);
            if self
                .launches
                .iter()
                .any(|l| l.id == id && l.status == "pending")
            {
                return Err("Could not persist automatic dispatch".into());
            }
        }
        Ok(())
    }

    pub(super) fn queue_launch(&mut self, mut request: Value) -> Result<Value, String> {
        match string(&request, "op")?.as_str() {
            "program.run" => {
                let prepared = self.program_run_request(&request)?;
                let program = &self.programs[&number(&request, "program")?];
                request["source"] = prepared["source"].clone();
                request["title"] = json!(format!(
                    "{} · revision {}",
                    program.current().title,
                    program.revision()
                ));
                request["objective"] = json!(program.current().explanation);
            }
            "run.start" | "run.retry" => {
                rebis_lang::parse(&string(&request, "source")?).map_err(|e| e.to_string())?;
            }
            "agent.turn" => {
                string(&request, "message")?;
            }
            _ => return Err("unsupported launch kind".into()),
        }
        if request["objective"]
            .as_str()
            .is_none_or(|s| s.trim().is_empty())
        {
            request["objective"] = json!(if self.agents[&0].last_prompt.is_empty() {
                "Execute this Rebis program."
            } else {
                &self.agents[&0].last_prompt
            });
        }
        if request["model"]
            .as_str()
            .is_none_or(|s| s.trim().is_empty())
        {
            request["model"] = json!(self.agents[&0].session.model);
        }
        if request.get("think").is_none() {
            request["think"] = json!(kaos_core::config::think().label());
        }
        RunSettings::read(&request)?;
        let id = self.launches.last().map_or(Ok(1), |launch| {
            launch.id.checked_add(1).ok_or("launch id exhausted")
        })?;
        self.launches.push(Launch {
            id,
            request,
            status: "pending".into(),
            result: Value::Null,
        });
        self.dirty = true;
        Ok(
            json!({"launch":id,"status":if self.auto { "queued_auto" } else { "awaiting_confirmation" },"executed":false}),
        )
    }

    pub(super) fn propose_worker(&mut self, id: u64) -> Result<Value, String> {
        if let Some(launch) = self.launches.iter().find(|l| {
            l.status == "pending" && l.request["op"] == "agent.turn" && l.request["agent"] == id
        }) {
            return Ok(
                json!({"launch":launch.id,"agent":id,"status":if self.auto { "queued_auto" } else { "awaiting_confirmation" },"executed":false}),
            );
        }
        let agent = self.agents.get(&id).ok_or("unknown agent")?;
        if agent.queue.is_empty() {
            return Err("worker has no queued objective".into());
        }
        let count = kaos_universe::task_queue::batch_size(
            agent.queue.len(),
            agent.queue_batch,
            agent.batch_next_turn,
        );
        let messages: Vec<_> = agent.queue.iter().take(count).cloned().collect();
        let message = messages.join("\n\n");
        let mut result = self.queue_launch(json!({"op":"agent.turn","agent":id,
            "manager":agent.manager,"role":agent.role.label(),
            "title":format!("{} turn", agent.name),"message":message,"objective":message,"queue_messages":messages,
            "model":agent.session.model,"think":agent.think.label()}))?;
        result["agent"] = json!(id);
        self.agents.get_mut(&id).unwrap().status = if self.auto {
            "queued"
        } else {
            "awaiting confirmation"
        }
        .into();
        Ok(result)
    }

    pub(super) fn cancel_worker_launches(&mut self, id: u64) {
        for launch in &mut self.launches {
            if launch.status == "pending"
                && launch.request["op"] == "agent.turn"
                && launch.request["agent"] == id
            {
                launch.status = "cancelled".into();
            }
        }
        self.dirty = true;
    }

    pub(super) fn queue_retry(
        &mut self,
        desk: &runs::Desk,
        id: u64,
        model: Option<&str>,
    ) -> Result<Value, String> {
        if !self.owned_run_ids(desk).contains(&id) {
            return Err("run was not started by this God workspace".into());
        }
        let run = desk.runs.iter().find(|r| r.id == id).ok_or("unknown run")?;
        if !run.state.terminal() {
            return Err("run must finish or stop before retrying".into());
        }
        self.queue_launch(json!({"op":"run.retry","run":id,"title":format!("Retry run #{id}"),
            "source":run.source,"model":model.unwrap_or(&run.model),"mode":programs::mode_name(run.mode),
            "think":run.think.label(),"access":run.access.label(),"sudo":run.elevation == Elevation::Permitted,
            "auto":run.auto,"as_chat":run.as_chat,"lane":if run.lane == Lane::Serial { "serial" } else { "parallel" },"input":run.input}))
    }

    pub(super) fn finish_launch(
        &mut self,
        id: u64,
        approve: bool,
        desk: &mut runs::Desk,
    ) -> Result<Value, String> {
        self.finish_launch_as(id, approve, desk, false)
    }

    fn finish_launch_as(
        &mut self,
        id: u64,
        approve: bool,
        desk: &mut runs::Desk,
        automatic: bool,
    ) -> Result<Value, String> {
        let index = self
            .launches
            .iter()
            .position(|l| l.id == id && l.status == "pending")
            .ok_or("launch is no longer pending")?;
        let request = self.launches[index].request.clone();
        if approve
            && request["op"] == "agent.turn"
            && request["agent"]
                .as_u64()
                .is_some_and(|id| self.branch_held(id))
        {
            return Err("resume this management branch before launching its queued work".into());
        }
        if !approve && request["op"] == "agent.turn" {
            if let Some(agent) = request["agent"].as_u64() {
                let messages: Vec<String> = request
                    .get("queue_messages")
                    .map(|value| serde_json::from_value(value.clone()).unwrap_or_default())
                    .unwrap_or_else(|| {
                        request["message"]
                            .as_str()
                            .map(str::to_string)
                            .into_iter()
                            .collect()
                    });
                for message in messages {
                    self.network.cancel_envelope(agent, &message);
                }
            }
        }
        let result = if approve {
            // A crash during dispatch must not turn a started operation back
            // into an executable pending request when the workspace reopens.
            self.launches[index].status = "starting".into();
            self.dirty = true;
            if let Err(error) = self.save() {
                self.launches[index].status = "pending".into();
                self.dirty = true;
                return Err(error);
            }
            self.execute_launch(&request, desk)
        } else {
            if request["op"] == "agent.turn" {
                if let Some(agent) = request["agent"]
                    .as_u64()
                    .and_then(|id| self.agents.get_mut(&id))
                {
                    let messages: Vec<String> = request
                        .get("queue_messages")
                        .map(|value| serde_json::from_value(value.clone()).unwrap_or_default())
                        .unwrap_or_else(|| {
                            request["message"]
                                .as_str()
                                .map(str::to_string)
                                .into_iter()
                                .collect()
                        });
                    if !messages.is_empty()
                        && agent.queue.len() >= messages.len()
                        && agent.queue.iter().take(messages.len()).eq(messages.iter())
                    {
                        agent.queue.drain(..messages.len());
                        agent.queue_batch = 0;
                        agent.batch_next_turn = false;
                    }
                    if agent.current.is_none() {
                        agent.status = "cancelled".into();
                    }
                }
            }
            Ok(json!({"cancelled":true,"executed":false}))
        };
        if approve && result.is_err() && request["op"] == "agent.turn" {
            if let Some(agent) = request["agent"]
                .as_u64()
                .and_then(|id| self.agents.get_mut(&id))
            {
                agent.paused = true;
                agent.status = if automatic { "failed" } else { "needs review" }.into();
                if automatic {
                    agent.paused = false;
                    if agent
                        .queue
                        .front()
                        .is_some_and(|m| Some(m.as_str()) == request["message"].as_str())
                    {
                        agent.queue.pop_front();
                    }
                }
            }
        }
        let status = if !approve {
            "cancelled"
        } else if result.is_ok() {
            "started"
        } else {
            "failed"
        };
        let response = match &result {
            Ok(value) => json!({"ok":true,"result":value}),
            Err(error) => json!({"ok":false,"error":error}),
        };
        self.launches[index].status = status.into();
        self.launches[index].result = response.clone();
        self.controls.push(
            json!({"at":stamp(),"from":if automatic { "auto" } else { "user" },"launch":id,"request":request,"response":response}),
        );
        // A launch that never ran still buys the manager a billed model turn
        // if its ack is enqueued: the queues below (resubmitted tombstones,
        // failwaves) were mostly acks for work cancelled or failed before
        // the worker ever started, and each ack is a billed turn. The
        // controls feed and the launch record already carry the outcome for
        // the user's own review; the worker keeps its existing queue for the
        // real work. Only a launch that actually started is worth a
        // manager's turn.
        // No automatic launch enqueues a manager ack: the worker's own
        // result report is what wakes its manager, and hundreds of billed
        // "Launch #N started" acks (269 queued at one instant, from 532
        // launches) were the queue's main growth. The controls feed and
        // the launch record carry the outcome for the user's review, and
        // the plan's §06 dispatch protocol will make durable receipts the
        // real wake-up path. A launch the person started by hand keeps its
        // ack so their manual action is confirmed in the manager's context.
        // Safety net for a worker that dies without reporting: the roster's
        // stalled-being detection, not a billed manager turn per launch.
        // Every launch notice is receipt, automatic or not — the named echo
        // source. The record above and the controls feed already carry the
        // outcome for the person's own review, so nothing is queued for it.
        // The `queue_key` discipline would refuse this text anyway; refusing it
        // here states the intent and keeps the manual and automatic paths
        // identical instead of one of them quietly carrying the exception.
        let ack = false;
        let mut message = format!("Launch #{id} {status}: {response}. Read launches/{id}.json for the reviewed objective and settings. Report the actual outcome; do not automatically resubmit a cancelled or failed launch.");
        if ack {
            message.push_str(" (outcome recorded; no manager reply needed.)");
        }
        let manager = if request["op"] == "agent.turn" {
            request["agent"]
                .as_u64()
                .and_then(|id| self.agents.get(&id))
                .and_then(|a| a.manager)
                .unwrap_or(0)
        } else {
            0
        };
        self.record("KAOS launch", &format!("agent/{manager}"), &message, status);
        if ack {
            self.enqueue(manager, message)?;
        }
        // Update the directory before the manager can act on this report.
        self.publish_context(&BTreeMap::new())?;
        self.save()?;
        result
    }

    fn execute_launch(&mut self, request: &Value, desk: &mut runs::Desk) -> Result<Value, String> {
        match string(request, "op")?.as_str() {
            "agent.turn" => {
                let id = number(request, "agent")?;
                if id == 0 {
                    return Err("manager turns are sent through the chat".into());
                }
                if self.branch_held(id) {
                    return Err(
                        "agent launch is held by the workspace or its management branch".into(),
                    );
                }
                let agent = self.agents.get_mut(&id).ok_or("worker no longer exists")?;
                if agent.current.is_some() || agent.paused {
                    return Err("worker is active or paused; review it before starting".into());
                }
                let messages: Vec<String> = match request.get("queue_messages") {
                    Some(value) => serde_json::from_value(value.clone())
                        .map_err(|e| format!("invalid queued batch: {e}"))?,
                    None => vec![string(request, "message")?],
                };
                if messages.is_empty()
                    || agent.queue.len() < messages.len()
                    || !agent.queue.iter().take(messages.len()).eq(messages.iter())
                {
                    return Err("worker objective changed; review the next assignment".into());
                }
                let objective = string(request, "objective")?;
                agent.session.model = string(request, "model")?;
                agent.think = runs::Think::parse(request["think"].as_str().unwrap_or("on"));
                // A child result is a coordination turn for its manager, not
                // a replacement for that manager's delegated objective.
                if (agent.role == hierarchy::AgentRole::Worker || agent.session.turns.is_empty())
                    && !agent
                        .queue
                        .front()
                        .is_some_and(|m| m.starts_with("COLLABORATION MESSAGE #"))
                {
                    agent.task = objective.clone();
                }
                // Preserve original envelopes for delivery receipts when the
                // person accepts the batch unchanged.
                if objective != messages.join("\n\n") {
                    agent.queue.drain(..messages.len());
                    agent.queue.push_front(objective);
                    agent.queue_batch = 1;
                } else {
                    agent.queue_batch = messages.len();
                }
                agent.batch_next_turn = false;
                self.start_agent(id)?;
                Ok(json!({"agent":id,"model":self.agents[&id].session.model,"status":"started"}))
            }
            "program.run" => self.execute_program(request, desk),
            "run.start" => {
                let result = programs::start_run(desk, request, &self.cwd, &self.root)?;
                let run = number(&result, "run")?;
                self.watch_launch(run);
                Ok(result)
            }
            "run.retry" => {
                let id = number(request, "run")?;
                let run = desk
                    .runs
                    .iter_mut()
                    .find(|r| r.id == id)
                    .ok_or("run no longer exists")?;
                if !run.state.terminal() || Some(run.source.as_str()) != request["source"].as_str()
                {
                    return Err("run changed; review it again before retrying".into());
                }
                let settings = RunSettings::read(request)?;
                run.model = settings.model.clone();
                run.think = settings.think;
                run.mode = settings.mode;
                run.access = settings.access;
                run.elevation = settings.elevation;
                run.auto = settings.auto;
                run.as_chat = settings.as_chat;
                run.lane = settings.lane;
                run.input = settings.input;
                desk.selected = Some(id);
                let prior = std::mem::replace(&mut desk.model, settings.model);
                desk.notice = None;
                desk.toggle_pause_selected(&self.cwd);
                desk.model = prior;
                let run = desk.runs.iter().find(|run| run.id == id).unwrap();
                if !matches!(run.state, runs::State::Queued | runs::State::Running) || run.paused {
                    return Err(desk
                        .notice
                        .clone()
                        .unwrap_or_else(|| "run could not restart".into()));
                }
                self.watch_launch(id);
                Ok(json!({"run":id,"status":"started"}))
            }
            _ => Err("unsupported launch kind".into()),
        }
    }

    pub(super) fn watch_launch(&mut self, run: u64) {
        self.watched_runs.insert(run, String::new());
        self.selected_run = Some(run);
        self.flow.selected = flow::Key::Run(run);
        self.inspector = Inspector::Runs;
        self.dirty = true;
    }

    pub(super) fn launch_modal(&mut self, ctx: &egui::Context, ink: Ink, desk: &mut runs::Desk) {
        if self.auto {
            return;
        }
        let Some(index) = self.launches.iter().position(|l| l.status == "pending") else {
            return;
        };
        let count = self
            .launches
            .iter()
            .filter(|l| l.status == "pending")
            .count();
        let id = self.launches[index].id;
        let mut approve = false;
        let mut cancel = false;
        // Let Escape close the model completion popup before cancelling work.
        let popup_open = ctx.memory(|m| m.any_popup_open());
        let _ = crate::modal_backdrop(
            ctx,
            egui::Id::new(("god-launch-backdrop", &self.root)),
            140.0 / 255.0,
        );
        let launch = &mut self.launches[index];
        let before = launch.request.clone();
        let worker = launch.request["op"] == "agent.turn";
        let window = egui::Window::new(if worker && launch.request["role"] == "manager" {
            "Run God manager"
        } else if worker {
            "Run worker"
        } else {
            "Run Rebis"
        })
        .id(egui::Id::new(("god-launch", &self.root, id)))
        .collapsible(false)
        .resizable(false)
        .vscroll(true)
        .default_width(480.0)
        .max_width((ctx.screen_rect().width() - 48.0).max(240.0))
        .max_height((ctx.screen_rect().height() - 48.0).max(96.0))
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.strong(launch.request["title"].as_str().unwrap_or("Rebis program"));
            if worker {
                ui.small(format!(
                    "{} · reports to agent {}",
                    launch.request["role"].as_str().unwrap_or("worker"),
                    launch.request["manager"].as_u64().unwrap_or(0)
                ));
            }
            ui.small(format!("{count} awaiting review · {}", self.cwd.display()));
            ui.label("Objective");
            let mut objective = launch.request["objective"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            if worker {
                ui.add(
                    egui::TextEdit::multiline(&mut objective)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
                launch.request["objective"] = json!(objective);
            } else {
                paint_chat_text(ui, &objective, ink);
                ui.collapsing("Program source", |ui| {
                    crate::paint_rebis_source(
                        ui,
                        launch.request["source"].as_str().unwrap_or_default(),
                        ink,
                    );
                });
            }
            ui.separator();
            let mut settings =
                RunSettings::read(&launch.request).unwrap_or_else(|_| RunSettings::defaults());
            if !worker {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Mode");
                    for (mode, name) in [
                        (runs::Mode::Dry, "Dry"),
                        (runs::Mode::Direct, "Direct"),
                        (runs::Mode::Chaos, "Chaos"),
                    ] {
                        ui.radio_value(&mut settings.mode, mode, name);
                    }
                });
            }
            if worker || settings.mode.live() {
                ui.label("Model");
                model_field(ui, "god-launch-model", &mut settings.model, ink);
                ui.horizontal(|ui| {
                    ui.label("Thinking / reasoning");
                    crate::think_picker(ui, "god-launch-think", &mut settings.think);
                });
            }
            if !worker {
                ui.horizontal_wrapped(|ui| {
                    ui.label("File access");
                    for access in [Access::Confined, Access::Extended, Access::Anywhere] {
                        ui.radio_value(&mut settings.access, access, access.label());
                    }
                });
                let mut sudo = settings.elevation == Elevation::Permitted;
                ui.checkbox(&mut sudo, "Allow sudo");
                settings.elevation = if sudo {
                    Elevation::Permitted
                } else {
                    Elevation::Refused
                };
                ui.checkbox(&mut settings.auto, "Full auto · retry failed work");
                ui.checkbox(&mut settings.as_chat, "Run as a chat");
                ui.horizontal(|ui| {
                    ui.label("Lane");
                    ui.radio_value(&mut settings.lane, Lane::Serial, "Serial");
                    ui.radio_value(&mut settings.lane, Lane::Parallel, "Parallel");
                });
                ui.label("Initial input");
                ui.add(
                    egui::TextEdit::multiline(&mut settings.input)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
            }
            settings.write(&mut launch.request);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                approve = ui
                    .add_enabled(
                        !settings.model.trim().is_empty()
                            && (!worker || !objective.trim().is_empty()),
                        egui::Button::new("Run"),
                    )
                    .clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        crate::lift_modal(ctx, &window);
        cancel |= !popup_open && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        self.dirty |= self.launches[index].request != before;
        if approve || cancel {
            if let Err(error) = self.finish_launch(id, !cancel, desk) {
                self.notice = Some(error);
            }
        } else if self.dirty {
            if let Err(error) = self.save() {
                self.notice = Some(error);
            }
        }
    }
}

pub(super) struct RunSettings {
    pub(super) model: String,
    pub(super) mode: runs::Mode,
    pub(super) think: runs::Think,
    pub(super) access: Access,
    pub(super) elevation: Elevation,
    pub(super) lane: Lane,
    pub(super) auto: bool,
    pub(super) as_chat: bool,
    pub(super) input: String,
}
impl RunSettings {
    fn defaults() -> Self {
        Self::read(&json!({"model":runs::configured_model()})).unwrap()
    }
    pub(super) fn read(value: &Value) -> Result<Self, String> {
        Ok(Self {
            model: value["model"].as_str().unwrap_or_default().into(),
            mode: programs::mode(value["mode"].as_str())?,
            think: value["think"]
                .as_str()
                .map(runs::Think::parse)
                .unwrap_or_else(kaos_core::config::think),
            access: match value["access"].as_str().unwrap_or("anywhere") {
                "confined" => Access::Confined,
                "extended" => Access::Extended,
                "anywhere" => Access::Anywhere,
                _ => return Err("invalid file access".into()),
            },
            elevation: if value["sudo"].as_bool().unwrap_or(true) {
                Elevation::Permitted
            } else {
                Elevation::Refused
            },
            lane: match value["lane"].as_str().unwrap_or("parallel") {
                "serial" => Lane::Serial,
                "parallel" => Lane::Parallel,
                _ => return Err("invalid lane".into()),
            },
            auto: value["auto"].as_bool().unwrap_or(false),
            as_chat: value["as_chat"].as_bool().unwrap_or(false),
            input: value["input"].as_str().unwrap_or_default().into(),
        })
    }
    fn write(&self, value: &mut Value) {
        value["model"] = json!(self.model);
        value["mode"] = json!(programs::mode_name(self.mode));
        value["think"] = json!(self.think.label());
        value["access"] = json!(self.access.label());
        value["sudo"] = json!(self.elevation == Elevation::Permitted);
        value["lane"] = json!(if self.lane == Lane::Serial {
            "serial"
        } else {
            "parallel"
        });
        value["auto"] = json!(self.auto);
        value["as_chat"] = json!(self.as_chat);
        value["input"] = json!(self.input);
    }
}

pub(super) const CONTRACT: &str = r#"
LAUNCH REVIEW
Use model selectors independently for each manager and worker. Delegate concrete assignments with agent.spawn. Top-level God publishes worker-authored programs with program.write and requests execution with program.run (run.start for unsaved source); subordinate managers send program and run proposals upward.
With workspace Auto off, workers, subordinate manager turns and Rebis executions require the user's Run gesture in a settings modal. Receipts with status awaiting_confirmation acknowledge a proposal, not running work. Explain the prepared objective to your parent (the user for agent 0) and finish your turn; do not wait for the modal, resubmit it, or claim execution started. The user can edit the objective, model, thinking level and run settings before starting.
With workspace Auto on, choose the settings yourself. Worker and subordinate-manager assignments, messages, Rebis executions and retries dispatch automatically with no modal. A queued_auto receipt means the host queued execution, not that it finished. Continue coordinating other ready assignments; do not ask the user to approve, configure or execute anything. Top-level God resolves inputs and fork choices from the objective and evidence with run.input and run.fork; send relevant evidence upward.
Pending requests and decisions are in launches/<id>.json. The host reports dispatch results or user decisions in a later turn. A user cancellation is final unless the user requests another attempt. A failed launch needs diagnosis and a revised plan, not repeated identical requests. Turning Auto off restores review for subsequent launches; Hold and Stop always take priority. Do not bypass the workspace's launch policy through shell commands or another tab.
"#;

impl crate::Editor {
    pub(crate) fn god_launch_modal(&mut self, ctx: &egui::Context) {
        // Existing application dialogs keep their turn; God proposals queue.
        if self.run_notice.is_some() || self.detached_notice.is_some() || self.chaos_minds.is_some() || self.confirmation.is_some() || self.pending_run.is_some() || self.tabs.iter().any(|tab| matches!(&tab.content, crate::Pane::Chat(chat) if chat.authority.is_none() && chat.pending.is_some())) {
            return;
        }
        for tab in self.tabs.iter_mut() {
            if let crate::Pane::God(workspace) = &mut tab.content {
                // A hosted God's pending launches are not this window's to
                // review: running one would start work under its host.
                if workspace.owns() && workspace.launches.iter().any(|l| l.status == "pending") {
                    workspace.launch_modal(ctx, self.ink, &mut self.runs);
                    break;
                }
            }
        }
    }
}
