use super::*;
use kaos_universe::rite::Rite;

impl Workspace {
    pub(super) fn push_queue_request(&mut self, value: &Value) -> Result<Value, String> {
        let beings: Vec<String> = match value.get("agents") {
            None => Vec::new(),
            Some(value) => value
                .as_array()
                .ok_or("agents must be an array of ids or names")?
                .iter()
                .map(|agent| {
                    agent
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| agent.as_u64().map(|id| id.to_string()))
                        .ok_or_else(|| "agents must contain ids or names".to_string())
                })
                .collect::<Result<_, _>>()?,
        };
        let count = match value.get("count").filter(|v| !v.is_null()) {
            None => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n > 0)
                    .ok_or("count must be a positive integer")?,
            ),
        };
        let answer = self.push_task_queue(&beings, count)?;
        Ok(
            json!({"status":if self.owns() { "prepared" } else { "queued_for_host" },"message":answer}),
        )
    }

    pub(super) fn push_task_queue(
        &mut self,
        beings: &[String],
        count: Option<usize>,
    ) -> Result<String, String> {
        let state = json!({"agents":self.agents.values().map(Agent::saved).collect::<Vec<_>>()});
        let batches = kaos_universe::task_queue::plan(&state, beings, count)?;
        if !self.owns() {
            return self.rite_through_host(&Rite::PushQueue {
                god: self.god_id(),
                beings: beings.to_vec(),
                count,
            });
        }
        let previous: Vec<_> = batches
            .iter()
            .map(|(id, _)| {
                let agent = &self.agents[id];
                (*id, agent.queue_batch, agent.batch_next_turn)
            })
            .collect();
        let launches = self.launches.clone();
        for (id, count) in &batches {
            // A pending launch must show the whole newly selected batch.
            self.cancel_worker_launches(*id);
            let agent = self.agents.get_mut(id).unwrap();
            agent.queue_batch = *count;
            agent.batch_next_turn = false;
        }
        self.dirty = true;
        if let Err(error) = self.save() {
            for (id, count, all) in previous {
                let agent = self.agents.get_mut(&id).unwrap();
                agent.queue_batch = count;
                agent.batch_next_turn = all;
            }
            self.launches = launches;
            return Err(error);
        }
        let answer = format!("prepared {} queued item(s) across {} agent(s); each batch runs in its next turn. Pauses, holds and launch review still apply",
            batches.iter().map(|(_, count)| count).sum::<usize>(), batches.len());
        self.record("user", "God queue", &answer, "prepared");
        Ok(answer)
    }

    /// Drop queued tasks in the selected beings, keeping what `keep` says.
    /// Validates the whole request before touching any queue; a hosted
    /// workspace leaves a rite for the owner instead of editing in place.
    pub(super) fn drop_task_queue(
        &mut self,
        beings: &[String],
        keep: kaos_universe::task_queue::Keep,
    ) -> Result<String, String> {
        let state = json!({"agents":self.agents.values().map(Agent::saved).collect::<Vec<_>>()});
        let targets = kaos_universe::task_queue::keep(&state, beings, keep)?;
        if !self.owns() {
            return self.rite_through_host(&Rite::DropQueue {
                god: self.god_id(),
                beings: beings.to_vec(),
                keep,
            });
        }
        let mut dropped = 0usize;
        for (id, _) in &targets {
            let agent = self.agents.get_mut(id).unwrap();
            let queue = std::mem::take(&mut agent.queue);
            let kept_len = match keep {
                kaos_universe::task_queue::Keep::All => queue.len(),
                kaos_universe::task_queue::Keep::First(n) => queue.len().min(n),
                kaos_universe::task_queue::Keep::Rest(n) => queue.len().saturating_sub(n),
                kaos_universe::task_queue::Keep::None => 0,
            };
            dropped += queue.len() - kept_len;
            // A stale batch would run tasks this rite just dropped.
            agent.queue_batch = 0;
            agent.batch_next_turn = false;
            agent.queue = match keep {
                kaos_universe::task_queue::Keep::All => queue,
                kaos_universe::task_queue::Keep::First(n) => {
                    queue.iter().take(n).cloned().collect()
                }
                kaos_universe::task_queue::Keep::Rest(n) => queue.iter().skip(n).cloned().collect(),
                kaos_universe::task_queue::Keep::None => VecDeque::new(),
            };
        }
        self.dirty = true;
        if let Err(error) = self.save() {
            self.notice = Some(format!(
                "dropped tasks, but the workspace did not save: {error}"
            ));
            return Err(error);
        }
        let answer = format!(
            "dropped {dropped} queued item(s) across {} agent(s)",
            targets.len()
        );
        self.record("user", "God queue", &answer, "dropped");
        Ok(answer)
    }

    /// Replace the whole queue of the selected beings with `items`, in order.
    /// Validates the whole request before touching any queue; a hosted
    /// workspace leaves a rite for the owner instead of editing in place.
    pub(super) fn remake_task_queue(
        &mut self,
        beings: &[String],
        items: &[String],
    ) -> Result<String, String> {
        let state = json!({"agents":self.agents.values().map(Agent::saved).collect::<Vec<_>>()});
        let targets = kaos_universe::task_queue::remake(&state, beings, items)?;
        if !self.owns() {
            return self.rite_through_host(&Rite::RemakeQueue {
                god: self.god_id(),
                beings: beings.to_vec(),
                items: items.to_vec(),
            });
        }
        for id in &targets {
            let agent = self.agents.get_mut(id).unwrap();
            agent.queue = items.iter().cloned().collect();
            agent.queue_batch = 0;
            agent.batch_next_turn = false;
        }
        self.dirty = true;
        if let Err(error) = self.save() {
            self.notice = Some(format!(
                "remade tasks, but the workspace did not save: {error}"
            ));
            return Err(error);
        }
        let answer = format!(
            "remade the queue of {} agent(s) with {} item(s)",
            targets.len(),
            items.len()
        );
        self.record("user", "God queue", &answer, "remade");
        Ok(answer)
    }

    /// Read the `agents` selector shared by every queue operation: an array
    /// of ids or names; omitted means the whole God.
    fn queue_beings(&self, value: &Value) -> Result<Vec<String>, String> {
        match value.get("agents") {
            None => Ok(Vec::new()),
            Some(value) => value
                .as_array()
                .ok_or("agents must be an array of ids or names")?
                .iter()
                .map(|agent| {
                    agent
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| agent.as_u64().map(|id| id.to_string()))
                        .ok_or_else(|| "agents must contain ids or names".to_string())
                })
                .collect(),
        }
    }

    /// Drop queued tasks in the selected beings, keeping what `keep` says.
    /// An unqueue-all request is `{"op":"god.queue.drop"}` with no `keep`.
    pub(super) fn drop_queue_request(&mut self, value: &Value) -> Result<Value, String> {
        let beings = self.queue_beings(value)?;
        let keep = match value.get("keep") {
            None | Some(serde_json::Value::Null) | Some(serde_json::Value::String(_)) => {
                match value.get("keep").and_then(|keep| keep.as_str()) {
                    None | Some("none") => kaos_universe::task_queue::Keep::None,
                    Some(_) => {
                        return Err("keep must be \"none\", {\"first\": n} or {\"rest\": n}".into())
                    }
                }
            }
            Some(keep) => {
                let first = keep.get("first").and_then(|n| n.as_u64());
                let rest = keep.get("rest").and_then(|n| n.as_u64());
                match (first, rest) {
                    (Some(n), None) => kaos_universe::task_queue::Keep::First(
                        usize::try_from(n).map_err(|_| "invalid queue keep")?,
                    ),
                    (None, Some(n)) => kaos_universe::task_queue::Keep::Rest(
                        usize::try_from(n).map_err(|_| "invalid queue keep")?,
                    ),
                    _ => {
                        return Err("keep must be \"none\", {\"first\": n} or {\"rest\": n}".into())
                    }
                }
            }
        };
        let answer = self.drop_task_queue(&beings, keep)?;
        Ok(
            json!({"status":if self.owns() { "prepared" } else { "queued_for_host" },"message":answer}),
        )
    }

    /// Replace the whole queue of the selected beings with `items`, in order.
    /// An empty `items` array empties the queue.
    pub(super) fn remake_queue_request(&mut self, value: &Value) -> Result<Value, String> {
        let beings = self.queue_beings(value)?;
        let items: Vec<String> = match value.get("items") {
            None => Vec::new(),
            Some(items) => items
                .as_array()
                .ok_or("items must be an array of task strings")?
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "items must contain task strings".to_string())
                })
                .collect::<Result<_, _>>()?,
        };
        let answer = self.remake_task_queue(&beings, &items)?;
        Ok(
            json!({"status":if self.owns() { "prepared" } else { "queued_for_host" },"message":answer}),
        )
    }

    pub(super) fn task_queue_ui(&mut self, ui: &mut egui::Ui, being: Option<u64>) {
        let queued: usize = self
            .agents
            .values()
            .filter(|agent| being.is_none_or(|id| id == agent.id))
            .map(|agent| agent.queue.len())
            .sum();
        if queued == 0 {
            return;
        }
        let mut push = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{queued} queued task(s)"));
            if ui.button("Push all together").on_hover_text("One batch per agent, when its current turn finishes. Holds and launch review still apply.").clicked() {
                push = Some(None);
            }
            if ui.button("Push next").on_hover_text("Take one queued item per agent in its next turn.").clicked() {
                push = Some(Some(1));
            }
        });
        if let Some(count) = push {
            let beings = being.map(|id| vec![id.to_string()]).unwrap_or_default();
            self.notice = Some(match self.push_task_queue(&beings, count) {
                Ok(answer) => answer,
                Err(error) => error,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Temp;
    use super::*;

    #[test]
    fn queue_push_snapshots_selected_agents_and_survives_reopening() {
        let temp = Temp::new("queue-push-snapshot");
        let mut workspace = temp.workspace();
        workspace
            .spawn(&json!({"name":"Scribe","task":"first"}))
            .unwrap();
        workspace.enqueue(1, "second".into()).unwrap();
        workspace.enqueue(0, "coordinate".into()).unwrap();
        workspace.agents.get_mut(&1).unwrap().held = true;
        workspace.agents.get_mut(&1).unwrap().paused = true;
        workspace.enabled = false;
        let receipt = workspace
            .push_queue_request(&json!({"op":"god.queue", "agents":["Scribe"]}))
            .unwrap();
        assert_eq!(receipt["status"], "prepared");
        assert_eq!(workspace.agents[&0].queue_batch, 0);
        assert_eq!(workspace.agents[&1].queue_batch, 2);
        assert!(!workspace.enabled);
        assert!(workspace.agents[&1].held && workspace.agents[&1].paused);
        workspace.enqueue(1, "arrived later".into()).unwrap();
        workspace.save().unwrap();
        let root = workspace.root.clone();
        drop(workspace);
        let mut reopened = Workspace::open_root(&root).unwrap();
        assert_eq!(reopened.agents[&1].queue_batch, 2);
        assert_eq!(reopened.agents[&1].queue.len(), 3);
        assert!(reopened
            .push_task_queue(&["0".into(), "missing".into()], Some(1))
            .is_err());
        assert_eq!(reopened.agents[&0].queue_batch, 0);
        assert_eq!(reopened.agents[&1].queue_batch, 2);
        reopened
            .push_queue_request(&json!({"agents":[1],"count":1}))
            .unwrap();
        assert_eq!(reopened.agents[&1].queue_batch, 1);
        assert!(reopened
            .push_queue_request(&json!({"agents":[1],"count":0}))
            .is_err());
        assert_eq!(reopened.agents[&1].queue_batch, 1);
    }

    #[test]
    fn cancelling_a_batch_removes_only_the_reviewed_items() {
        let temp = Temp::new("queue-push-cancel");
        let mut workspace = temp.workspace();
        workspace
            .spawn(&json!({"name":"Scribe","task":"first"}))
            .unwrap();
        workspace.enqueue(1, "second".into()).unwrap();
        workspace.push_task_queue(&[], None).unwrap();
        let launch = workspace.propose_worker(1).unwrap()["launch"]
            .as_u64()
            .unwrap();
        let request = &workspace
            .launches
            .iter()
            .find(|l| l.id == launch)
            .unwrap()
            .request;
        assert_eq!(request["objective"], "first\n\nsecond");
        workspace.enqueue(1, "later".into()).unwrap();
        workspace
            .finish_launch(launch, false, &mut runs::Desk::default())
            .unwrap();
        assert_eq!(
            workspace.agents[&1]
                .queue
                .iter()
                .cloned()
                .collect::<Vec<_>>(),
            vec!["later"]
        );
        assert_eq!(workspace.agents[&1].queue_batch, 0);
    }

    #[test]
    fn hosted_queue_push_reaches_the_owner_without_overwriting_its_workspace() {
        let temp = Temp::new("queue-push-hosted");
        let mut owner = temp.workspace();
        owner
            .spawn(&json!({"name":"Scribe","task":"first"}))
            .unwrap();
        owner.enqueue(1, "second".into()).unwrap();
        owner.save().unwrap();
        let before = std::fs::read(owner.root.join("workspace.json")).unwrap();
        let mut hosted = Workspace::open_root_or_hosted(&owner.root).unwrap();
        assert!(!hosted.owns());
        hosted.push_task_queue(&["1".into()], Some(2)).unwrap();
        assert_eq!(
            std::fs::read(owner.root.join("workspace.json")).unwrap(),
            before
        );
        let rites = kaos_universe::delivery::collect(&owner.root.join("universe/inbox"));
        assert_eq!(rites.len(), 1);
        owner.perform_rite(&rites[0]).unwrap();
        assert_eq!(owner.agents[&1].queue_batch, 2);
        assert_eq!(owner.agents[&1].queue.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn approving_a_batch_delivers_all_envelopes_and_keeps_late_arrivals() {
        use std::os::unix::fs::PermissionsExt;
        let temp = Temp::new("queue-push-approve");
        let program = temp.0.join("queue-worker");
        std::fs::write(
            &program,
            "#!/bin/sh\ncat >/dev/null\nprintf 'batch complete\\n'\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut workspace = temp.workspace();
        workspace.desk.test_program = Some(program);
        workspace.enabled = true;
        workspace
            .spawn(&json!({"name":"Scribe","task":"first"}))
            .unwrap();
        let envelope = workspace
            .route_message(0, 1, "second".into(), None)
            .unwrap();
        workspace.push_task_queue(&["1".into()], None).unwrap();
        let batch = workspace.agents[&1]
            .queue
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n");
        let launch = workspace.propose_worker(1).unwrap()["launch"]
            .as_u64()
            .unwrap();
        workspace.enqueue(1, "later".into()).unwrap();
        workspace
            .finish_launch(launch, true, &mut runs::Desk::default())
            .unwrap();
        assert_eq!(workspace.agents[&1].last_prompt, batch);
        assert_eq!(
            workspace.agents[&1]
                .queue
                .iter()
                .cloned()
                .collect::<Vec<_>>(),
            vec!["later"]
        );
        assert_eq!(workspace.agents[&1].queue_batch, 0);
        assert!(
            workspace.network.messages[&envelope["message"].as_u64().unwrap()].delivery
                == network::Delivery::Delivered
        );
        workspace.stop_all();
    }
}
