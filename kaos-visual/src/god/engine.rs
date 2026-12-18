//! Executable Rebis policy over the workspace's typed host capabilities.
use super::*;

pub(super) const SOURCE: &str = include_str!("orchestration.rebis");

#[derive(Default)]
pub(super) struct Engine {
    pub(super) executions: Vec<Value>,
    cache: BTreeMap<String, (Value, Value)>,
}

struct Host<'a> {
    phase: &'a str,
    state: &'a Value,
}
impl rebis_lang::Oracle for Host<'_> {
    fn fire(&self, prompt: &str) -> Option<String> {
        self.try_fire(prompt).ok().flatten()
    }
    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        let (name, input) = prompt
            .split_once("\n\nINPUT:\n")
            .map_or((prompt, None), |(name, input)| (name, Some(input)));
        let yes = |value: bool| if value { "1" } else { "0" }.to_string();
        let answer = match name {
            "routing?" => yes(self.phase == "route"),
            "scheduling?" => yes(self.phase == "schedule"),
            "connected?" => yes(self.state["connected"] == true),
            "enabled?" => yes(self.state["enabled"] == true),
            "auto?" => yes(self.state["auto"] == true),
            "observe-agents" => json!({"agents":self.state["agents"]}).to_string(),
            "observe-launches" => json!({"launches":self.state["launches"]}).to_string(),
            "schedule-agents" | "dispatch-launches" => {
                let value: Value =
                    serde_json::from_str(input.ok_or("Rebis did not route the queue snapshot")?)
                        .map_err(|e| e.to_string())?;
                let key = if name == "schedule-agents" {
                    "agents"
                } else {
                    "launches"
                };
                if value[key] != self.state[key] {
                    return Err("routed queue snapshot changed".into());
                }
                value.to_string()
            }
            "deliver-message" => {
                json!({"deliver":true,"from":self.state["from"],"to":self.state["to"]}).to_string()
            }
            "reject-message" => json!({"deliver":false}).to_string(),
            "await-review" => json!({"held":"review"}).to_string(),
            "hold" => json!({"held":"dispatch disabled"}).to_string(),
            _ => return Err(format!("unknown orchestration host binding: {name}")),
        };
        Ok(Some(answer))
    }
}

impl Engine {
    pub(super) fn restore(value: &Value) -> Result<Self, String> {
        if value.is_null() {
            return Ok(Self::default());
        }
        Ok(Self {
            executions: value["executions"]
                .as_array()
                .ok_or("invalid orchestration history")?
                .clone(),
            cache: BTreeMap::new(),
        })
    }
    #[cfg(test)]
    pub(super) fn saved(&self) -> Value {
        json!({"executions":self.executions})
    }
    pub(super) fn decide(&mut self, phase: &str, state: Value) -> Result<Value, String> {
        self.evaluate(SOURCE, phase, state)
    }
    fn evaluate(&mut self, source: &str, phase: &str, state: Value) -> Result<Value, String> {
        if phase != "route" && source == SOURCE {
            if let Some((prior, decision)) =
                self.cache.get(phase).filter(|(prior, _)| *prior == state)
            {
                let _ = prior;
                return Ok(decision.clone());
            }
        }
        let expression = rebis_lang::parse(source).map_err(|e| e.to_string())?;
        let host = Host {
            phase,
            state: &state,
        };
        let mut events = Vec::new();
        let result = rebis_lang::orchestrate_with_limits(
            &expression,
            &mut rebis_lang::Record::from_texts::<&str>(&[]),
            &host,
            &rebis_lang::NoModules,
            rebis_lang::RuntimeLimits::standard()
                .with_model_calls(16)
                .with_macro_expansions(128)
                .with_module_imports(0),
            &mut |event| events.push(format!("{event:?}")),
        );
        let decision = if !result.diagnostics.is_empty() {
            Err(result
                .diagnostics
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"))
        } else {
            result
                .output
                .as_deref()
                .ok_or_else(|| "orchestration returned no decision".to_string())
                .and_then(|text| serde_json::from_str::<Value>(text).map_err(|e| e.to_string()))
        };
        self.executions.push(json!({"id":self.executions.len()+1,"at":stamp(),"phase":phase,"source":source,
            "input":state,"events":events,"output":decision.as_ref().ok(),"error":decision.as_ref().err(),
            "bindings":result.firings.iter().map(|f| json!({"binding":f.agent,"input":f.prompt,"output":f.answer})).collect::<Vec<_>>()}));
        let decision = decision?;
        if source == SOURCE {
            self.cache.insert(phase.into(), (state, decision.clone()));
        }
        Ok(decision)
    }
    pub(super) fn execution_path(execution: &Value) -> String {
        format!("orchestration/executions/{}.json", execution["id"])
    }

    /// Executions are append-only, so those before `from` are already published.
    pub(super) fn context_files(&self, files: &mut BTreeMap<String, String>, from: usize) {
        files.insert("orchestration/source.rebis".into(), SOURCE.into());
        files.insert("orchestration/status.json".into(), json!({"engine":"rebis-lang","executions":self.executions.len(),"last":self.executions.last()}).to_string());
        for execution in self.executions.iter().skip(from) {
            files.insert(Self::execution_path(execution), execution.to_string());
        }
    }
    pub(super) fn ui(&self, ui: &mut egui::Ui, ink: Ink) {
        ui.strong("Rebis orchestration");
        ui.label("This program drives agent scheduling, launch policy and message routing through native host bindings.");
        ui.small(format!(
            "{} recorded evaluations · no model calls for scheduling",
            self.executions.len()
        ));
        if ui.button("Copy Rebis").clicked() {
            ui.output_mut(|o| o.copied_text = SOURCE.into());
        }
        crate::paint_rebis_panel(ui, SOURCE, ink);
        for execution in self.executions.iter().rev().take(60) {
            ui.collapsing(
                format!(
                    "#{} · {} · {}",
                    execution["id"],
                    execution["phase"].as_str().unwrap_or(""),
                    if execution["error"].is_null() {
                        "evaluated"
                    } else {
                        "failed"
                    }
                ),
                |ui| {
                    for binding in execution["bindings"].as_array().into_iter().flatten() {
                        ui.label(format!(
                            "{} → {}",
                            binding["binding"].as_str().unwrap_or(""),
                            binding["output"].as_str().unwrap_or("")
                        ));
                    }
                    ui.collapsing("Execution data", |ui| {
                        ui.monospace(serde_json::to_string_pretty(execution).unwrap_or_default());
                    });
                },
            );
        }
    }
}

impl Workspace {
    pub(super) fn engine_decide(&mut self, phase: &str, state: Value) -> Result<Value, String> {
        let before = self.engine.executions.len();
        let decision = self.engine.decide(phase, state);
        self.dirty |= self.engine.executions.len() != before;
        decision
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rebis_gates_and_arrows_drive_real_scheduling_decisions() {
        let mut engine = Engine::default();
        let state = json!({"enabled":true,"auto":true,"agents":[0,2],"launches":[3,4]});
        assert_eq!(
            engine.decide("schedule", state.clone()).unwrap()["agents"],
            json!([0, 2])
        );
        assert_eq!(
            engine.decide("launch", state.clone()).unwrap()["launches"],
            json!([3, 4])
        );
        assert!(engine.executions[0]["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e.as_str().unwrap().contains("FlowRouted")));
        assert_eq!(
            engine
                .decide(
                    "launch",
                    json!({"enabled":true,"auto":false,"launches":[3]})
                )
                .unwrap()["held"],
            "review"
        );
        assert_eq!(
            engine
                .decide("schedule", json!({"enabled":false,"agents":[0,2]}))
                .unwrap()["held"],
            "dispatch disabled"
        );
        assert_eq!(
            engine
                .decide("route", json!({"connected":true,"from":1,"to":2}))
                .unwrap()["deliver"],
            true
        );
        assert_eq!(
            engine
                .decide("route", json!({"connected":false,"from":1,"to":2}))
                .unwrap()["deliver"],
            false
        );
        // Altering the executed gate changes the decision, proving this is not
        // a diagram of decisions already taken by Rust.
        assert_eq!(
            engine
                .evaluate(
                    "(% 0 \"dispatch-launches\" \"hold\")",
                    "launch",
                    state.clone()
                )
                .unwrap()["held"],
            "dispatch disabled"
        );
        assert!(engine
            .evaluate("\"unknown-binding\"", "launch", state)
            .is_err());
        let restored = Engine::restore(&engine.saved()).unwrap();
        assert_eq!(restored.executions, engine.executions);
    }
}
