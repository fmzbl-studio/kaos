//! Rebis programs reviewed in the manager conversation, then run by revision.
use super::*;

#[derive(Clone)]
pub(super) struct Revision {
    pub(super) title: String,
    pub(super) source: String,
    pub(super) explanation: String,
}

#[derive(Clone)]
pub(super) struct Program {
    pub(super) id: u64,
    pub(super) revisions: Vec<Revision>,
    /// The source for each execution belongs to this exact saved revision.
    pub(super) runs: Vec<(u64, u64)>,
}

impl Program {
    pub(super) fn revision(&self) -> u64 {
        self.revisions.len() as u64
    }
    pub(super) fn current(&self) -> &Revision {
        self.revisions.last().expect("program has a revision")
    }

    pub(super) fn saved(&self) -> Value {
        json!({"id":self.id,"revisions":self.revisions.iter().map(|r|
            json!({"title":r.title,"source":r.source,"explanation":r.explanation})).collect::<Vec<_>>(),
            "runs":self.runs})
    }

    pub(super) fn restored(value: &Value) -> Result<Self, String> {
        let revisions = value["revisions"]
            .as_array()
            .ok_or("missing program revisions")?
            .iter()
            .map(|r| {
                Ok(Revision {
                    title: string(r, "title")?,
                    source: string(r, "source")?,
                    explanation: string(r, "explanation")?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if revisions.is_empty() {
            return Err("program has no revision".into());
        }
        let runs = value["runs"]
            .as_array()
            .ok_or("missing program runs")?
            .iter()
            .map(|run| {
                let id = run[0].as_u64().ok_or("invalid program run")?;
                let revision = run[1]
                    .as_u64()
                    .filter(|r| *r > 0 && *r <= revisions.len() as u64)
                    .ok_or("invalid run revision")?;
                Ok((id, revision))
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            id: number(value, "id")?,
            revisions,
            runs,
        })
    }

    pub(super) fn context_files(&self, files: &mut BTreeMap<String, String>) {
        let current = self.current();
        let base = format!("programs/{}", self.id);
        files.insert(
            format!("{base}/status.json"),
            json!({"program":self.id,"revision":self.revision(),
            "title":current.title,"syntax_error":syntax_error(&current.source),"runs":self.runs})
            .to_string(),
        );
        files.insert(format!("{base}/source.rebis"), current.source.clone());
        files.insert(
            format!("{base}/explanation.md"),
            current.explanation.clone(),
        );
        for (index, revision) in self.revisions.iter().enumerate() {
            files.insert(
                format!("{base}/revisions/{}.rebis", index + 1),
                revision.source.clone(),
            );
            files.insert(
                format!("{base}/revisions/{}.md", index + 1),
                revision.explanation.clone(),
            );
        }
    }
}

fn syntax_error(source: &str) -> Option<String> {
    rebis_lang::parse(source)
        .err()
        .map(|error| error.to_string())
}

pub(super) fn mode(value: Option<&str>) -> Result<runs::Mode, String> {
    match value.unwrap_or("direct") {
        "dry" => Ok(runs::Mode::Dry),
        "direct" => Ok(runs::Mode::Direct),
        "chaos" => Ok(runs::Mode::Chaos),
        _ => Err("mode must be dry, direct or chaos".into()),
    }
}

pub(super) fn mode_name(mode: runs::Mode) -> &'static str {
    match mode {
        runs::Mode::Dry => "dry",
        runs::Mode::Direct => "direct",
        runs::Mode::Chaos => "chaos",
    }
}

/// Both the program panel and the manager's command channel launch through
/// the normal run desk, preserving other tabs' launch preferences.
pub(super) fn start_run(
    desk: &mut runs::Desk,
    value: &Value,
    cwd: &Path,
    owner: &Path,
) -> Result<Value, String> {
    use kaos_core::run_model::{Authority, Scope};
    let source = string(value, "source")?;
    rebis_lang::parse(&source).map_err(|e| e.to_string())?;
    let settings = super::launches::RunSettings::read(value)?;
    let prior = (
        desk.mode,
        desk.think,
        desk.model.clone(),
        desk.authority,
        desk.access,
        desk.elevation,
        desk.auto,
        desk.scope,
        desk.as_chat,
        desk.input.clone(),
        desk.draft_source.clone(),
    );
    desk.mode = settings.mode;
    desk.think = settings.think;
    if let Some(model) = value["model"].as_str().filter(|s| !s.trim().is_empty()) {
        desk.model = model.into();
    }
    desk.authority = Authority::Session;
    desk.access = settings.access;
    desk.elevation = settings.elevation;
    desk.auto = settings.auto;
    desk.scope = Scope::Program;
    desk.as_chat = settings.as_chat;
    desk.input = settings.input;
    let id = desk.submit(source, Some(settings.lane), cwd, None);
    if let Some(run) = desk.runs.iter_mut().find(|run| run.id == id) {
        run.god_workspace = Some(owner.to_path_buf());
    }
    (
        desk.mode,
        desk.think,
        desk.model,
        desk.authority,
        desk.access,
        desk.elevation,
        desk.auto,
        desk.scope,
        desk.as_chat,
        desk.input,
        desk.draft_source,
    ) = prior;
    Ok(json!({"run":id}))
}

impl Workspace {
    pub(super) fn write_program(&mut self, value: &Value) -> Result<Value, String> {
        let revision = Revision {
            title: string(value, "title")?,
            source: string(value, "source")?,
            explanation: string(value, "explanation")?,
        };
        let syntax_error = syntax_error(&revision.source);
        let id = if value.get("program").is_some() {
            let id = number(value, "program")?;
            let program = self.programs.get_mut(&id).ok_or("unknown program")?;
            if number(value, "revision")? != program.revision() {
                return Err(format!(
                    "program {id} changed; read programs/{id}/ before revising it"
                ));
            }
            program.revisions.push(revision);
            id
        } else {
            let id = self
                .programs
                .keys()
                .next_back()
                .copied()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("program id exhausted")?;
            self.programs.insert(
                id,
                Program {
                    id,
                    revisions: vec![revision],
                    runs: Vec::new(),
                },
            );
            id
        };
        self.selected_program = Some(id);
        self.inspector = Inspector::Programs;
        self.dirty = true;
        Ok(
            json!({"program":id,"revision":self.programs[&id].revision(),"path":format!("programs/{id}/source.rebis"),
            "syntax_error":syntax_error,"executed":false}),
        )
    }

    pub(super) fn program_run_request(&self, value: &Value) -> Result<Value, String> {
        let id = number(value, "program")?;
        let program = self.programs.get(&id).ok_or("unknown program")?;
        if number(value, "revision")? != program.revision() {
            return Err(format!(
                "program {id} changed; review revision {} before running it",
                program.revision()
            ));
        }
        let revision = program.current();
        rebis_lang::parse(&revision.source).map_err(|e| e.to_string())?;
        Ok(json!({"op":"run.start","source":revision.source,
            "model":value["model"].as_str().filter(|m|!m.trim().is_empty()).unwrap_or(&self.agents[&0].session.model),
            "mode":mode_name(mode(value["mode"].as_str())?),"input":value["input"].as_str().unwrap_or_default()}))
    }

    pub(super) fn run_program(
        &mut self,
        value: &Value,
        _desk: &mut runs::Desk,
    ) -> Result<Value, String> {
        let mut value = value.clone();
        value["op"] = json!("program.run");
        self.queue_launch(value)
    }

    pub(super) fn execute_program(
        &mut self,
        value: &Value,
        desk: &mut runs::Desk,
    ) -> Result<Value, String> {
        let current = self.program_run_request(value)?;
        if current["source"] != value["source"] {
            return Err("program source changed; review this revision again".into());
        }
        let result = start_run(desk, value, &self.cwd, &self.root)?;
        let id = number(value, "program")?;
        let revision = number(value, "revision")?;
        let run = number(&result, "run")?;
        self.programs
            .get_mut(&id)
            .unwrap()
            .runs
            .push((run, revision));
        self.watched_runs.insert(run, String::new());
        self.selected_program = Some(id);
        self.selected_run = Some(run);
        self.flow.selected = flow::Key::Run(run);
        self.inspector = Inspector::Runs;
        self.dirty = true;
        Ok(json!({"program":id,"revision":revision,"run":run}))
    }

    pub(super) fn programs_ui(&mut self, ui: &mut egui::Ui, ink: Ink, desk: &mut runs::Desk) {
        ui.strong("Rebis programs");
        if self.programs.is_empty() {
            ui.label("Ask God to write a Rebis program. Its code and explanation appear here as a draft you can discuss and revise.");
            if ui.button("Ask God to write a program").clicked() {
                self.input = "Write a Rebis program that ".into();
                self.target = 0;
                self.dirty = true;
            }
            return;
        }
        for program in self.programs.values() {
            if ui
                .selectable_label(
                    self.selected_program == Some(program.id),
                    format!(
                        "{} · revision {}",
                        program.current().title,
                        program.revision()
                    ),
                )
                .clicked()
            {
                self.selected_program = Some(program.id);
                self.dirty = true;
            }
        }
        let Some(id) = self.selected_program else {
            return;
        };
        let Some(program) = self.programs.get(&id) else {
            return;
        };
        let revision = program.revision();
        let current = program.current();
        ui.separator();
        paint_chat_text(ui, &current.explanation, ink);
        crate::paint_rebis_panel(ui, &current.source, ink);
        let error = syntax_error(&current.source);
        if let Some(error) = &error {
            ui.colored_label(ink.danger, format!("Draft needs a syntax fix: {error}"));
        } else {
            ui.small("Syntax parses · ready for review");
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Copy code").clicked() {
                ui.output_mut(|o| o.copied_text = current.source.clone());
            }
            if ui.button("Ask for changes").clicked() {
                self.input = format!("Change program #{id}, revision {revision}: ");
                self.target = 0;
                self.dirty = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (runs::Mode::Direct, "Live"),
                (runs::Mode::Dry, "Dry run"),
                (runs::Mode::Chaos, "Chaos"),
            ] {
                if ui
                    .selectable_value(&mut self.program_mode, mode, label)
                    .changed()
                {
                    self.dirty = true;
                }
            }
        });
        let launch = ui
            .add_enabled(
                error.is_none(),
                egui::Button::new(format!("Run revision {revision}")),
            )
            .clicked();
        ui.small("You can also tell God to change this program or run this revision in the chat.");
        if program.revisions.len() > 1 {
            ui.collapsing("Earlier revisions", |ui| {
                for (index, version) in program.revisions.iter().enumerate().rev().skip(1) {
                    ui.push_id(index, |ui| {
                        ui.collapsing(
                            format!("Revision {} · {}", index + 1, version.title),
                            |ui| {
                                paint_chat_text(ui, &version.explanation, ink);
                                crate::paint_rebis_source(ui, &version.source, ink);
                            },
                        );
                    });
                }
            });
        }
        for (run, version) in &program.runs {
            if ui
                .link(format!("Run #{run} · revision {version}"))
                .clicked()
            {
                self.selected_run = Some(*run);
                self.inspector = Inspector::Runs;
            }
        }
        if launch {
            let request = json!({"op":"program.run","program":id,"revision":revision,"mode":mode_name(self.program_mode)});
            let result = self.run_program(&request, desk);
            let response = match result {
                Ok(result) => json!({"ok":true,"result":result}),
                Err(error) => {
                    self.notice = Some(error.clone());
                    json!({"ok":false,"error":error})
                }
            };
            self.controls
                .push(json!({"at":stamp(),"from":"user","request":request,"response":response}));
            self.dirty = true;
        }
    }
}

pub(super) const CONTRACT: &str = r#"
REBIS PROGRAM WORKFLOW
Coordinate Rebis authorship and execution through workers. Delegate writing and revisions; publish the source they return and explain it to the user.
Have the authoring worker read rebis/docs/AGENT_GUIDE.md and the relevant files under rebis/ in the context directory before using unfamiliar Rebis syntax. These are the reference documents bundled with the running parser.
When asked to write a program, or when you choose Rebis as the best workflow for the user's objective, assign a worker to author it. Ask the worker to read the bundled reference and return complete source and an explanation. Read its result, then use program.write to publish that returned source and explanation in the Programs panel. Do not merely promise a program or leave its only copy in a chat code fence.
Drafting and revising do not launch a run. When the user asks for changes, read programs/<id>/source.rebis, explanation.md and status.json, delegate the revision to a worker, then publish its returned source on the same program with its current revision. Explain what changed. A stale revision is refused; read the current version and apply the requested changes to it.
When execution is needed to fulfil the objective, proactively call program.run with the returned program id and current revision. Also do so when the user explicitly asks to run it. Respect draft-only or do-not-run requests. Use the default direct mode unless another mode was requested. With Auto off, execution waits for the user's launch settings modal. With Auto on, choose settings and the host executes automatically; do not ask for approval. A pending receipt returns a launch id. Report a run id only after the host confirms dispatch. Review output when the host reports completion. Use program.run for saved programs so executions retain their revision history.
The current program selected by the user is recorded in workspace.json. Programs and all their revisions survive later chat turns and reopening the workspace.
Requests:
{"op":"program.write","title":"Name","source":"complete Rebis source","explanation":"What it does, inputs and expected output"}
{"op":"program.write","program":1,"revision":1,"title":"Name","source":"revised source","explanation":"What changed and how it now works"}
{"op":"program.run","program":1,"revision":2,"mode":"direct"}
program.write saves a draft and returns its id, revision and any syntax diagnostic without executing it. Correct syntax errors by updating the draft. program.run refuses stale revisions or unparseable source and accepts optional model and input fields. Its initial result is a pending launch id; the host reports the run id after automatic dispatch or user review, according to workspace Auto. Never claim execution succeeded before reading the receipt and run output.
"#;
