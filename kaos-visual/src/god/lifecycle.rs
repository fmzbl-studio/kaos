//! Ending work: deleting agents and their branches, and clearing a God to
//! start again from a blank workspace.
use super::*;

const FINISHED: [&str; 4] = ["done", "failed", "stopped", "cancelled"];

impl Workspace {
    fn branch(&self, id: u64) -> BTreeSet<u64> {
        self.agents
            .keys()
            .copied()
            .filter(|member| *member == id || self.is_descendant(*member, id))
            .collect()
    }

    /// Stop an agent and its descendants, then remove them, their transcripts,
    /// peer links, mailboxes and pending launches.
    pub(super) fn delete_agent(&mut self, id: u64) -> Result<Value, String> {
        if !self.owns() {
            return Err(self.needs_ownership("delete its agents"));
        }
        if id == 0 {
            return Err("God itself cannot be deleted; clear the workspace to start again".into());
        }
        let name = self.agents.get(&id).ok_or("unknown agent")?.name.clone();
        let members = self.branch(id);
        self.control_branch(id, "stop")?;
        for member in &members {
            let Some(agent) = self.agents.remove(member) else {
                continue;
            };
            self.desk.cancel_session(&agent.session.id, &self.cwd);
            self.worker_requests.remove(member);
            self.saved_sessions.remove(member);
            match std::fs::remove_file(Agent::session_path(&self.root, *member)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    self.notice =
                        Some(format!("Could not remove agent {member}'s transcript: {e}"));
                }
                _ => {}
            }
            self.flow.forget(flow::Key::Agent(*member));
        }
        for launch in &mut self.launches {
            if launch.status == "pending"
                && launch.request["op"] == "agent.turn"
                && launch.request["agent"]
                    .as_u64()
                    .is_some_and(|a| members.contains(&a))
            {
                launch.status = "cancelled".into();
            }
        }
        self.network.forget(&members);
        if members.contains(&self.selected) {
            self.selected = 0;
        }
        if members.contains(&self.target) {
            self.target = 0;
        }
        if self.agent_modal.is_some_and(|m| members.contains(&m)) {
            self.agent_modal = None;
        }
        let others = members.len() - 1;
        self.record(
            "user",
            &format!("agent/{id}"),
            &if others == 0 {
                format!("Deleted agent {id} ({name}).")
            } else {
                format!("Deleted agent {id} ({name}) and its {others} descendants.")
            },
            "applied",
        );
        self.dirty = true;
        Ok(json!({"deleted":members}))
    }

    /// Remove every branch whose agents have all finished. Returns how many
    /// agents were removed.
    pub(super) fn delete_finished(&mut self) -> Result<usize, String> {
        if !self.owns() {
            return Err(self.needs_ownership("remove its finished agents"));
        }
        let before = self.agents.len();
        let ids: Vec<u64> = self.agents.keys().copied().filter(|id| *id != 0).collect();
        for id in ids {
            if !self.agents.contains_key(&id) {
                continue;
            }
            let finished = self.branch(id).iter().all(|member| {
                let agent = &self.agents[member];
                agent.current.is_none()
                    && agent.queue.is_empty()
                    && FINISHED.contains(&agent.status.as_str())
            });
            if finished {
                self.delete_agent(id)?;
            }
        }
        Ok(before - self.agents.len())
    }

    /// Stop everything and return this God to a blank workspace. God keeps
    /// its name, model and thinking level; `keep_programs` keeps the saved
    /// Rebis programs. This God's runs are stopped and released.
    pub(super) fn clear(
        &mut self,
        keep_programs: bool,
        desk: &mut runs::Desk,
    ) -> Result<(), String> {
        if !self.owns() {
            return Err(self.needs_ownership("clear it"));
        }
        self.stop_all();
        for id in self.owned_run_ids(desk) {
            if desk.runs.iter().any(|r| r.id == id && !r.state.terminal()) {
                desk.selected = Some(id);
                desk.cancel_selected(&self.cwd);
            }
            if let Some(run) = desk.runs.iter_mut().find(|r| r.id == id) {
                run.god_workspace = None;
                run.persisted_terminal = false;
            }
        }
        let prior = &self.agents[&0];
        let mut god = Agent::new(
            0,
            prior.name.clone(),
            prior.task.clone(),
            prior.session.model.clone(),
            &self.cwd,
        );
        god.think = prior.think;
        self.agents = BTreeMap::from([(0, god)]);
        self.next_agent = 1;
        self.saved_history.clear()?;
        self.messages.clear();
        self.controls.clear();
        self.watched_runs.clear();
        if keep_programs {
            for program in self.programs.values_mut() {
                program.runs.clear();
            }
        } else {
            self.programs.clear();
            self.selected_program = None;
        }
        self.launches.clear();
        self.selected_run = None;
        self.recovery = launches::Recovery::default();
        self.network.clear();
        self.engine = engine::Engine::default();
        self.flow = flow::View::default();
        self.worker_requests.clear();
        self.request_dir = None;
        self.desk = actions::Desk::default();
        self.selected = 0;
        self.agent_modal = None;
        self.input.clear();
        self.target = 0;
        self.spawn_name.clear();
        self.spawn_task.clear();
        self.spawn_model.clear();
        self.spawn_manager = false;
        self.inspector = Inspector::Activity;
        self.context.clear();
        self.context_path = "/".into();
        self.context_query.clear();
        self.context_branch.clear();
        self.saved_sessions.clear();
        self.pending_receipts.clear();
        self.request_cursor = 0;
        self.published_logs = [0; 3];
        self.published_dynamic.clear();
        self.published_network.clear();
        self.published_turns.clear();
        self.god_mail.clear();
        self.wake.clear();
        self.enabled = self.auto;
        self.notice = None;
        for dir in [
            "sessions", "traces", "prompts", "control", "context", "mail",
        ] {
            match std::fs::remove_dir_all(self.root.join(dir)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
        }
        self.dirty = true;
        self.flow_dirty = true;
        self.save()?;
        self.save_flow()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn(workspace: &mut Workspace, parent: u64, role: &str) -> u64 {
        workspace
            .apply_manager(parent, &json!({"op":"agent.spawn","name":format!("{role} team"),"task":"bounded fixture assignment","role":role}))
            .unwrap()
            .unwrap()["agent"]
            .as_u64()
            .unwrap()
    }

    #[test]
    fn deleting_an_agent_removes_its_branch_links_mail_and_launches() {
        let temp = super::super::tests::Temp::new("delete-agent");
        let mut workspace = temp.workspace();
        let manager = spawn(&mut workspace, 0, "manager");
        let worker = spawn(&mut workspace, manager, "worker");
        let other = spawn(&mut workspace, 0, "worker");
        workspace
            .connect_agents(&json!({"from":worker,"to":other}))
            .unwrap();
        workspace
            .route_message(worker, other, "handoff".into(), None)
            .unwrap();
        workspace.save().unwrap();
        assert!(workspace
            .root
            .join(format!("sessions/{worker}.session"))
            .exists());
        workspace.selected = worker;
        assert!(workspace.delete_agent(0).is_err());
        let receipt = workspace
            .apply_manager(0, &json!({"op":"agent.delete","agent":manager}))
            .unwrap()
            .unwrap();
        assert_eq!(receipt["deleted"], json!([manager, worker]));
        assert_eq!(
            workspace.agents.keys().copied().collect::<Vec<_>>(),
            vec![0, other]
        );
        assert!(workspace.network.links.is_empty());
        assert!(workspace.network.messages.is_empty());
        assert_eq!(workspace.selected, 0);
        assert!(workspace
            .launches
            .iter()
            .filter(|l| l.request["agent"] == manager || l.request["agent"] == worker)
            .all(|l| l.status == "cancelled"));
        workspace.validate_hierarchy().unwrap();
        workspace.save().unwrap();
        assert!(!workspace
            .root
            .join(format!("sessions/{worker}.session"))
            .exists());
        drop(workspace);
        let mut reopened = temp.workspace();
        assert_eq!(reopened.agents.len(), 2);
        assert!(
            spawn(&mut reopened, 0, "worker") > other,
            "deleted ids are never reused"
        );
    }

    #[test]
    fn subordinate_managers_delete_only_their_descendants() {
        let temp = super::super::tests::Temp::new("delete-scope");
        let mut workspace = temp.workspace();
        let manager = spawn(&mut workspace, 0, "manager");
        let sibling = spawn(&mut workspace, 0, "worker");
        let child = spawn(&mut workspace, manager, "worker");
        for target in [0, manager, sibling] {
            assert!(workspace
                .apply_manager(manager, &json!({"op":"agent.delete","agent":target}))
                .unwrap()
                .is_err());
        }
        workspace
            .apply_manager(manager, &json!({"op":"agent.delete","agent":child}))
            .unwrap()
            .unwrap();
        assert!(!workspace.agents.contains_key(&child));
    }

    #[test]
    fn remove_finished_keeps_branches_with_live_or_queued_work() {
        let temp = super::super::tests::Temp::new("delete-finished");
        let mut workspace = temp.workspace();
        let manager = spawn(&mut workspace, 0, "manager");
        let done = spawn(&mut workspace, manager, "worker");
        let busy = spawn(&mut workspace, 0, "worker");
        let alone = spawn(&mut workspace, 0, "worker");
        for id in [manager, done, alone] {
            let agent = workspace.agents.get_mut(&id).unwrap();
            agent.queue.clear();
            agent.status = "done".into();
        }
        assert_eq!(workspace.delete_finished().unwrap(), 3);
        assert_eq!(
            workspace.agents.keys().copied().collect::<Vec<_>>(),
            vec![0, busy]
        );
    }

    #[test]
    fn clearing_a_god_starts_again_from_a_blank_workspace() {
        let temp = super::super::tests::Temp::new("clear-god");
        let mut workspace = temp.workspace();
        workspace.agents.get_mut(&0).unwrap().session.model = "fixture-model".into();
        spawn(&mut workspace, 0, "manager");
        workspace.enqueue(0, "objective".into()).unwrap();
        workspace
            .agents
            .get_mut(&0)
            .unwrap()
            .session
            .push(Role::User, "objective");
        workspace
            .write_program(&json!({"title":"Plan","source":"(+ 1 2)","explanation":"adds"}))
            .unwrap();
        workspace.input = "draft".into();
        workspace.save().unwrap();
        workspace.publish_context(&BTreeMap::new()).unwrap();
        let mut desk = runs::Desk::default();
        workspace.clear(true, &mut desk).unwrap();
        assert_eq!(workspace.agents.len(), 1);
        assert!(workspace.agents[&0].session.turns.is_empty());
        assert!(workspace.agents[&0].queue.is_empty());
        assert!(!workspace.branch_held(0), "a cleared God accepts new work");
        assert_eq!(workspace.agents[&0].session.model, "fixture-model");
        assert!(
            workspace.messages.is_empty()
                && workspace.controls.is_empty()
                && workspace.launches.is_empty()
        );
        assert_eq!(workspace.programs.len(), 1, "programs were kept");
        assert!(workspace.input.is_empty());
        assert!(!workspace.root.join("context").exists());
        workspace.clear(false, &mut desk).unwrap();
        assert!(workspace.programs.is_empty());
        drop(workspace);
        let reopened = temp.workspace();
        assert_eq!(reopened.agents.len(), 1);
        assert_eq!(reopened.next_agent, 1);
    }
}
