//! Management authority comes from the authenticated channel and persisted tree.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AgentRole {
    Manager,
    Worker,
    /// Animated by a Rebis program — its task — which it performs on each
    /// charge. A worker's authority; see `kaos_universe::theurgy`.
    Program,
}

impl AgentRole {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Manager => "manager",
            Self::Worker => "worker",
            Self::Program => "program",
        }
    }

    pub(super) fn parse(role: &str) -> Result<Self, String> {
        match role {
            "manager" => Ok(Self::Manager),
            "worker" => Ok(Self::Worker),
            "program" => Ok(Self::Program),
            _ => Err("role must be manager, worker or program".into()),
        }
    }

    pub(super) fn restored(value: &Value) -> Result<Self, String> {
        match value.get("role") {
            None => Ok(if number(value, "id")? == 0 {
                Self::Manager
            } else {
                Self::Worker
            }),
            Some(role) => Self::parse(role.as_str().ok_or("invalid agent role")?),
        }
    }
}

impl Workspace {
    pub(super) fn require_manager(&self, id: u64) -> Result<(), String> {
        if self
            .agents
            .get(&id)
            .is_some_and(|a| a.role == AgentRole::Manager)
        {
            Ok(())
        } else {
            Err("only managers can delegate or control descendants".into())
        }
    }

    pub(super) fn validate_hierarchy(&self) -> Result<(), String> {
        let root = self.agents.get(&0).ok_or("missing God agent")?;
        if root.role != AgentRole::Manager || root.manager.is_some() {
            return Err("agent 0 must be the root manager".into());
        }
        for agent in self.agents.values().filter(|a| a.id != 0) {
            let mut id = agent.id;
            let mut seen = BTreeSet::new();
            while id != 0 {
                if !seen.insert(id) {
                    return Err("management hierarchy contains a cycle".into());
                }
                id = self
                    .agents
                    .get(&id)
                    .and_then(|a| a.manager)
                    .ok_or("every subordinate must have a manager")?;
                self.require_manager(id)?;
            }
        }
        Ok(())
    }

    pub(super) fn is_descendant(&self, id: u64, manager: u64) -> bool {
        let mut parent = self.agents.get(&id).and_then(|a| a.manager);
        for _ in 0..self.agents.len() {
            let Some(id) = parent else { return false };
            if id == manager {
                return true;
            }
            parent = self.agents.get(&id).and_then(|a| a.manager);
        }
        false
    }

    pub(super) fn management_depth(&self, id: u64) -> usize {
        let mut parent = self.agents.get(&id).and_then(|a| a.manager);
        let mut depth = 0;
        while let Some(id) = parent {
            depth += 1;
            if depth >= self.agents.len() {
                break;
            }
            parent = self.agents.get(&id).and_then(|a| a.manager);
        }
        depth
    }

    /// A local pause survives an ancestor's pause/resume cycle. Stops also hold
    /// later reports until the user or a supervising manager explicitly resumes.
    pub(super) fn branch_held(&self, id: u64) -> bool {
        let mut next = Some(id);
        for _ in 0..self.agents.len() {
            let Some(id) = next else { return false };
            let Some(agent) = self.agents.get(&id) else {
                return true;
            };
            if agent.paused || agent.held {
                return true;
            }
            next = agent.manager;
        }
        next.is_some()
    }

    pub(super) fn management_label(&self, agent: &Agent) -> String {
        match agent.manager {
            Some(id) => format!(
                "{} · reports to {} (#{id})",
                agent.role.label(),
                self.agents[&id].name
            ),
            None => "God · user's manager".into(),
        }
    }

    pub(super) fn apply_manager(
        &mut self,
        actor: u64,
        value: &Value,
    ) -> Option<Result<Value, String>> {
        if let Err(error) = self.require_manager(actor) {
            return Some(Err(error));
        }
        let op = value["op"].as_str().unwrap_or_default();
        match op {
            "agent.spawn" => Some(if actor == 0 { self.spawn(value) } else { self.spawn_as(actor, value) }),
            "agent.message" => Some((|| self.route_message(actor, number(value, "agent")?, string(value, "message")?, value["reply_to"].as_u64()))()),
            "agent.control" => Some((|| {
                let id = number(value, "agent")?;
                if !self.is_descendant(id, actor) {
                    return Err("managers may control only their descendants; their own lifecycle belongs to their supervisor".into());
                }
                self.control_agent(id, &string(value, "action")?)
            })()),
            "agent.connect" => Some((|| {
                for key in ["from", "to"] {
                    let id = number(value, key)?;
                    if actor != 0 && id != actor && !self.is_descendant(id, actor) {
                        return Err("connections must stay inside your management branch; ask your parent to connect other branches".into());
                    }
                }
                self.connect_agents(value)
            })()),
            "agent.model" => Some((|| {
                let id = number(value, "agent")?;
                let model = string(value, "model")?;
                if model.trim().is_empty() {
                    return Err("model must name a model".into());
                }
                // A God chooses its own agents' models. Agent 0 may set any
                // model in the workspace, including its own; a subordinate
                // manager only the models of its own descendants.
                if actor != 0 && !self.is_descendant(id, actor) {
                    return Err("managers may set models only for their own descendants".into());
                }
                let agent = self.agents.get_mut(&id).ok_or("unknown agent")?;
                agent.session.model = model.trim().to_string();
                self.dirty = true;
                Ok(json!({"agent":id,"model":model.trim(),"applies":"from its next turn"}))
            })()),
            "agent.delete" => Some((|| {
                let id = number(value, "agent")?;
                if !self.is_descendant(id, actor) {
                    return Err("managers may delete only their descendants".into());
                }
                self.delete_agent(id)
            })()),
            "abraxas.message" if actor == 0 => Some((|| {
                let message = string(value, "message")?;
                let kind = value["kind"].as_str().unwrap_or("update");
                self.message_abraxas(kind, &message)
            })()),
            "context.list" | "context.read" | "context.search" | "context.select" => Some(context_request(&self.context_view(), value)),
            "program.write" if actor == 0 => Some(self.write_program(value)),
            "god.list" | "god.message" | "god.create" if actor == 0 => Some(self.apply_gods(value)),
            // The Universe belongs to agent 0: a law is an instruction to
            // every being in it, including this manager's own parent.
            "universe.state" | "universe.plan" | "universe.cast" | "universe.decree"
            | "universe.remember" | "universe.recall" if actor == 0 => Some(self.apply_universe(value)),
            _ if actor == 0 => None,
            _ => Some(Err("workspace programs, runs, tabs and settings belong to top-level God; send your parent the proposed operation and evidence with agent.message".into())),
        }
    }

    pub(super) fn report_completion(
        &mut self,
        id: u64,
        reply: &str,
        status: &str,
    ) -> Result<(), String> {
        // A vigil that saw nothing says exactly `nothing`, and a watcher that
        // reported "all clear" every quarter of an hour would bury the manager
        // it exists to protect. The turn is still recorded; only the wake-up
        // is skipped.
        let vigil_was_quiet = {
            let agent = self.agents.get_mut(&id).ok_or("unknown agent")?;
            let on_vigil = std::mem::take(&mut agent.on_vigil);
            on_vigil && status != "failed" && kaos_universe::Vigil::quiet(reply)
        };
        let agent = &self.agents[&id];
        let parent = agent.manager;
        let role = agent.role.label().to_string();
        let name = agent.name.clone();
        if vigil_was_quiet {
            self.record(
                &format!("agent/{id}"),
                "vigil",
                "watched · nothing to report",
                status,
            );
            return Ok(());
        }
        let report = format!("{role} {id} ({name}) {status}. Read agents/{id}/turns/ for the complete result and trace, review it, then coordinate the next step and report upward. Subordinate manager answers may describe ongoing work; inspect their descendants before declaring the assignment complete.");
        let recipient = parent.map_or_else(|| "Abraxas".into(), |id| format!("agent/{id}"));
        self.record(&format!("agent/{id}"), &recipient, reply, status);
        if let Some(parent) = parent {
            self.enqueue(parent, report)?;
        } else {
            let kind = kaos_universe::upward::completion_kind(status, reply);
            // Stewardship is a record, not a gate: every report rises to
            // Abraxas, whoever tends the Pleroma.
            self.message_abraxas(kind, reply)?;
        }
        Ok(())
    }

    /// The edge above agent 0. Every other being reaches this point through
    /// its manager; the root God alone may address Abraxas, which persists the
    /// message until its Home conversation can show it to the person.
    pub(super) fn message_abraxas(&mut self, kind: &str, message: &str) -> Result<Value, String> {
        let god = self.god_id();
        let catalogue_root = kaos_universe::universe_dir_in(&self.gods_store());
        let catalog = kaos_universe::Catalog::open_in(&catalogue_root)?;
        let multiverse = catalog.home_of(&god);
        let registry = multiverse.registry()?;
        let universe = registry.home_of(&god);
        let id = kaos_universe::upward::post(
            &catalogue_root,
            &god,
            &self.display_name(),
            &multiverse.id,
            &universe.id,
            kind,
            message,
        )?;
        self.record("God", "Abraxas", message, "sent upward");
        Ok(json!({"message":id,"to":"Abraxas","kind":kind,"durable":true}))
    }

    pub(super) fn control_branch(&mut self, id: u64, action: &str) -> Result<Value, String> {
        let agent = self.agents.get(&id).ok_or("unknown agent")?;
        let members: Vec<_> = self
            .agents
            .keys()
            .copied()
            .filter(|member| *member == id || self.is_descendant(*member, id))
            .collect();
        if action == "stop" {
            for member in members.iter().rev() {
                self.control_single_agent(*member, action)?;
            }
        } else if matches!(action, "pause" | "resume") {
            let was_paused = agent.paused;
            let was_held = agent.held;
            let prior_status = agent.status.clone();
            let before: BTreeMap<_, _> = members
                .iter()
                .map(|id| (*id, self.branch_held(*id)))
                .collect();
            let agent = self.agents.get_mut(&id).unwrap();
            agent.paused = action == "pause";
            if action == "resume" {
                agent.held = false;
            }
            agent.status = if agent.paused {
                "paused"
            } else if agent.current.is_some() {
                "running"
            } else if agent.queue.is_empty() {
                "idle"
            } else {
                "queued"
            }
            .into();
            let mut changed: Vec<(String, bool)> = Vec::new();
            for member in &members {
                let held = self.branch_held(*member);
                if held != before[member] && self.agents[member].current.is_some() {
                    let session = self.agents[member].session.id.clone();
                    if !self.desk.pause_session(&session, held) {
                        let agent = self.agents.get_mut(&id).unwrap();
                        agent.paused = was_paused;
                        agent.held = was_held;
                        agent.status = prior_status;
                        for (session, prior) in changed {
                            self.desk.pause_session(&session, prior);
                        }
                        return Err(
                            "could not change pause state for the whole management branch".into(),
                        );
                    }
                    changed.push((session, before[member]));
                }
            }
            if action == "resume" {
                self.enabled = true;
            }
            self.dirty = true;
        } else {
            if self.agents[&id]
                .manager
                .is_some_and(|parent| self.branch_held(parent))
            {
                return Err("resume the supervising manager before retrying this agent".into());
            }
            return self.control_single_agent(id, action);
        }
        Ok(json!({"agent":id,"status":self.agents[&id].status,"branch":members}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn hierarchy_interrupt_resumes_inherited_process_pauses_and_preserves_local_pauses() {
        use std::os::unix::fs::PermissionsExt;
        let temp = super::super::tests::Temp::new("hierarchy-interrupt-pause");
        let program = temp.0.join("fake-kaos");
        std::fs::write(
            &program,
            r#"#!/usr/bin/env python3
import os, pathlib, sys, time
sys.stdin.read()
path = pathlib.Path(os.environ['KAOS_GOD_TRACE_PATH'] + '.heartbeat')
path.parent.mkdir(parents=True, exist_ok=True)
for count in range(800):
    path.write_text(str(count))
    time.sleep(0.01)
print('chat    final answer')
print('finite pause fixture complete')
"#,
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut workspace = temp.workspace();
        workspace.desk.test_program = Some(program);
        let manager = spawn(&mut workspace, 0, "manager");
        let worker = spawn(&mut workspace, manager, "worker");
        let locally_paused = spawn(&mut workspace, manager, "worker");
        workspace.enqueue(0, "fixture objective".into()).unwrap();
        for id in [0, manager, worker, locally_paused] {
            workspace.start_agent(id).unwrap();
        }
        let beat = |id| {
            std::fs::read_to_string(workspace.root.join(format!("traces/{id}-1.txt.heartbeat")))
                .ok()
                .and_then(|text| text.parse::<u64>().ok())
                .unwrap_or(0)
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        while [0, manager, worker, locally_paused]
            .iter()
            .any(|id| beat(*id) < 2)
        {
            assert!(Instant::now() < deadline, "fixture did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
        let root = workspace.root.clone();
        let beat = |id| {
            std::fs::read_to_string(root.join(format!("traces/{id}-1.txt.heartbeat")))
                .ok()
                .and_then(|text| text.parse::<u64>().ok())
                .unwrap_or(0)
        };
        workspace.control_agent(locally_paused, "pause").unwrap();
        workspace.control_agent(0, "pause").unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let paused = [beat(manager), beat(worker), beat(locally_paused)];
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!([beat(manager), beat(worker), beat(locally_paused)], paused);
        workspace.input = "new fixture instruction".into();
        workspace.submit_message(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while beat(manager) <= paused[0] || beat(worker) <= paused[1] {
            assert!(
                Instant::now() < deadline,
                "inherited process pause was not resumed"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(beat(locally_paused), paused[2]);
        assert!(workspace.agents[&locally_paused].paused);
        assert!(!workspace.branch_held(manager));
        workspace.stop_all();
    }

    #[cfg(unix)]
    #[test]
    fn hierarchy_manager_launch_uses_control_protocol_and_worker_keeps_task_authority() {
        use std::os::unix::fs::PermissionsExt;
        let temp = super::super::tests::Temp::new("hierarchy-process-roles");
        let program = temp.0.join("fake-kaos");
        // Two finite fixture processes exercise environment and receipts. No
        // provider or live recursive agent is ever invoked.
        std::fs::write(
            &program,
            r#"#!/usr/bin/env python3
import json, os, pathlib, re, sys, time
prompt = sys.stdin.read()
manager = int(re.search(r'You are .*?\(agent (\d+)\)', prompt)[1]) == 1
sudo = os.environ['KAOS_ALLOW_SUDO'] == '1'
assert os.environ['KAOS_AUTHORITY'] == ('answer' if manager and not sudo else 'commands')
assert os.environ['KAOS_AUTHORITY'] == ('answer' if manager and not sudo else 'commands')
assert bool(os.environ.get('KAOS_GOD_REQUEST_DIR')) == manager
assert ('CONTROL REQUEST DIRECTORY:' in prompt) == manager
if manager:
    assert 'subordinate God manager, agent 1, reporting to agent 0' in prompt
    assert 'Do not contact the user directly' in prompt
    directory = pathlib.Path(os.environ['KAOS_GOD_REQUEST_DIR'])
    pending = directory / 'child.tmp'
    pending.write_text(json.dumps({'op':'agent.spawn','name':'fixture worker','task':'check worker authority','manager':0}))
    pending.rename(directory / 'child.json')
    receipt = directory.parent / 'receipts/child.json'
    deadline = time.monotonic() + 5
    while not receipt.exists() and time.monotonic() < deadline: time.sleep(0.01)
    assert json.loads(receipt.read_text())['result']['manager'] == 1
else:
    assert 'your manager (agent 1)' in prompt
    assert 'PEER REQUEST DIRECTORY:' in prompt
print('chat    final answer')
print('fixture environment verified')
"#,
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut workspace = temp.workspace();
        workspace.desk.test_program = Some(program);
        let manager = spawn(&mut workspace, 0, "manager");
        let worker = 2;
        workspace.enabled = true;
        workspace.start_ready().unwrap();
        workspace.dispatch_auto(&mut runs::Desk::default()).unwrap();
        assert_eq!(
            workspace.active_count(),
            0,
            "Auto off keeps subordinate managers behind launch review"
        );
        assert!(workspace.launches.iter().all(|l| l.status == "pending"));
        workspace.enabled = false;
        let ctx = crate::test_context();
        for id in [manager, worker] {
            let launch = workspace
                .launches
                .iter()
                .find(|l| l.request["agent"] == id)
                .unwrap()
                .id;
            workspace
                .finish_launch(launch, true, &mut runs::Desk::default())
                .unwrap();
            workspace.agents.get_mut(&0).unwrap().queue.clear();
            let deadline = Instant::now() + Duration::from_secs(5);
            while workspace.agents[&id].current.is_some() {
                // Service receipts without running root's queued coordination
                // turns. The fixture child is launched only after review.
                workspace.enabled = true;
                assert!(workspace.drain_requests().is_empty());
                workspace.enabled = false;
                workspace.poll(&ctx, &BTreeMap::new());
                assert!(Instant::now() < deadline, "fixture did not settle");
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(
                workspace.agents[&id].status,
                "done",
                "{}",
                workspace.agents[&id].session.turns.last().unwrap().text
            );
            assert!(workspace.agents[&id]
                .session
                .turns
                .last()
                .unwrap()
                .text
                .contains("fixture environment verified"));
            assert!(!workspace.worker_requests.contains_key(&id));
            if id == worker {
                assert!(
                    workspace.agents[&0].queue.is_empty(),
                    "leaf result stays with its parent"
                );
                assert!(workspace.agents[&manager]
                    .queue
                    .iter()
                    .any(|m| m.contains("worker 2")));
            }
        }
        let assignment = workspace.agents[&manager].task.clone();
        workspace.desk.test_program = Some(PathBuf::from("/bin/true"));
        let proposal = workspace.propose_worker(manager).unwrap();
        workspace
            .finish_launch(
                proposal["launch"].as_u64().unwrap(),
                true,
                &mut runs::Desk::default(),
            )
            .unwrap();
        assert_eq!(
            workspace.agents[&manager].task, assignment,
            "child reports do not replace the manager's objective"
        );
        workspace.stop_all();
    }

    fn spawn(workspace: &mut Workspace, parent: u64, role: &str) -> u64 {
        workspace.apply_manager(parent, &json!({"op":"agent.spawn","name":format!("{role} team"),"task":"bounded fixture assignment","role":role})).unwrap().unwrap()["agent"].as_u64().unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn hierarchy_root_only_workspace_schedules_its_coordination_turn() {
        let temp = super::super::tests::Temp::new("hierarchy-root-schedule");
        let mut workspace = temp.workspace();
        // A finite local executable exercises scheduling without a provider.
        workspace.desk.test_program = Some(PathBuf::from("/bin/true"));
        workspace.enqueue(0, "fixture objective".into()).unwrap();
        workspace.enabled = true;
        workspace.start_ready().unwrap();
        assert!(workspace.agents[&0].current.is_some());
        assert!(workspace.agents[&0].queue.is_empty());
        assert!(workspace.launches.is_empty());
        workspace.stop_all();
    }

    #[cfg(unix)]
    #[test]
    fn hierarchy_auto_schedules_every_level_of_a_full_depth_chain() {
        for roles in [&["manager"][..], &["manager", "manager", "worker"][..]] {
            let temp = super::super::tests::Temp::new("hierarchy-chain-schedule");
            let mut workspace = temp.workspace();
            workspace.desk.test_program = Some(PathBuf::from("/bin/true"));
            let mut parent = 0;
            for role in roles {
                parent = spawn(&mut workspace, parent, role);
            }
            workspace.enqueue(0, "fixture objective".into()).unwrap();
            workspace.enabled = true;
            workspace.auto = true;
            workspace.start_ready().unwrap();
            assert_eq!(workspace.active_count(), 1, "only root starts directly");
            workspace.dispatch_auto(&mut runs::Desk::default()).unwrap();
            assert_eq!(workspace.active_count(), workspace.agents.len());
            assert!(workspace.agents[&parent].current.is_some());
            assert!(workspace.launches.iter().all(|l| l.status == "started"));
            workspace.stop_all();
        }
    }

    #[test]
    fn hierarchy_roles_parents_and_legacy_state_round_trip() {
        let temp = super::super::tests::Temp::new("hierarchy-restore");
        let mut workspace = temp.workspace();
        assert!(!workspace.branch_held(0), "root-only workspace is runnable");
        let manager = spawn(&mut workspace, 0, "manager");
        let middle = spawn(&mut workspace, manager, "manager");
        let worker = spawn(&mut workspace, middle, "worker");
        assert!(
            !workspace.branch_held(worker),
            "a full-depth chain is runnable"
        );
        assert_eq!(workspace.management_depth(worker), 3);
        workspace.control_agent(manager, "pause").unwrap();
        workspace.save().unwrap();
        drop(workspace);
        let workspace = temp.workspace();
        assert_eq!(workspace.agents[&middle].role, AgentRole::Manager);
        assert_eq!(workspace.agents[&worker].manager, Some(middle));
        assert!(
            workspace.branch_held(worker),
            "branch Hold persists across reopen"
        );
        let files = workspace.context_files();
        let graph: Value = serde_json::from_str(&files["network/graph.json"]).unwrap();
        assert_eq!(
            graph["management"],
            json!([{"manager":0,"agent":manager},{"manager":manager,"agent":middle},{"manager":middle,"agent":worker}])
        );
        let status: Value =
            serde_json::from_str(&files[&format!("agents/{middle}/status.json")]).unwrap();
        assert_eq!(status["role"], "manager");
        assert_eq!(status["manager"], manager);
        for id in [0, worker] {
            let mut legacy = workspace.agents[&id].saved();
            legacy.as_object_mut().unwrap().remove("role");
            legacy.as_object_mut().unwrap().remove("manager");
            let restored = Agent::restored(&legacy, &workspace.root).unwrap();
            assert_eq!(restored.manager, (id != 0).then_some(0));
            assert_eq!(
                restored.role,
                if id == 0 {
                    AgentRole::Manager
                } else {
                    AgentRole::Worker
                }
            );
        }
    }

    #[test]
    fn hierarchy_rejects_cycles_workers_as_parents_and_invalid_roots() {
        let temp = super::super::tests::Temp::new("hierarchy-validation");
        let mut workspace = temp.workspace();
        let manager = spawn(&mut workspace, 0, "manager");
        let worker = spawn(&mut workspace, manager, "worker");
        workspace.agents.get_mut(&manager).unwrap().manager = Some(manager);
        assert!(workspace
            .validate_hierarchy()
            .unwrap_err()
            .contains("cycle"));
        workspace.agents.get_mut(&manager).unwrap().manager = Some(worker);
        assert!(workspace.validate_hierarchy().is_err());
        workspace.agents.get_mut(&manager).unwrap().manager = Some(999);
        assert!(workspace.validate_hierarchy().is_err());
        workspace.agents.get_mut(&manager).unwrap().manager = None;
        assert!(workspace.validate_hierarchy().is_err());
        workspace.agents.get_mut(&manager).unwrap().manager = Some(0);
        workspace.agents.get_mut(&0).unwrap().role = AgentRole::Worker;
        assert!(workspace.validate_hierarchy().is_err());
        assert!(workspace
            .spawn(&json!({"name":"bad","task":"bad","role":true}))
            .is_err());
    }

    #[test]
    fn hierarchy_authenticates_parent_and_scopes_manager_controls() {
        let temp = super::super::tests::Temp::new("hierarchy-scope");
        let mut workspace = temp.workspace();
        let manager = spawn(&mut workspace, 0, "manager");
        let sibling = spawn(&mut workspace, 0, "manager");
        let result = workspace.apply_manager(manager, &json!({"op":"agent.spawn","name":"child","task":"work","role":"manager","manager":sibling,"actor":0})).unwrap().unwrap();
        let child = result["agent"].as_u64().unwrap();
        assert_eq!(
            result["manager"], manager,
            "payload cannot forge parent identity"
        );
        let worker = spawn(&mut workspace, child, "worker");
        for target in [0, manager, sibling] {
            assert!(workspace
                .apply_manager(
                    manager,
                    &json!({"op":"agent.control","agent":target,"action":"stop"})
                )
                .unwrap()
                .is_err());
        }
        assert!(workspace
            .apply_manager(
                manager,
                &json!({"op":"agent.control","agent":worker,"action":"pause"})
            )
            .unwrap()
            .is_ok());
        assert!(workspace
            .apply_manager(
                manager,
                &json!({"op":"agent.connect","from":worker,"to":sibling})
            )
            .unwrap()
            .is_err());
        assert!(workspace
            .apply_manager(
                manager,
                &json!({"op":"agent.spawn","name":"bad peer","task":"work","peers":[sibling]})
            )
            .unwrap()
            .is_err());
        for op in [
            "run.start",
            "run.input",
            "run.fork",
            "program.write",
            "tab.open",
            "settings.set",
        ] {
            assert!(workspace
                .apply_manager(manager, &json!({"op":op}))
                .unwrap()
                .unwrap_err()
                .contains("top-level God"));
        }
        assert!(workspace
            .apply_peer(worker, &json!({"op":"agent.spawn","role":"manager"}))
            .is_err());
        assert!(workspace
            .apply_manager(
                manager,
                &json!({"op":"abraxas.message","kind":"question","message":"Can we proceed?"}),
            )
            .unwrap()
            .unwrap_err()
            .contains("top-level God"));
        let delivery = workspace
            .route_message(worker, child, "evidence".into(), None)
            .unwrap();
        assert_eq!(delivery["from"], worker);
        workspace
            .route_message(
                child,
                worker,
                "follow up".into(),
                delivery["message"].as_u64(),
            )
            .unwrap();
        assert!(workspace
            .route_message(child, sibling, "unconnected".into(), None)
            .is_err());
        workspace
            .apply_manager(0, &json!({"op":"agent.connect","from":child,"to":sibling}))
            .unwrap()
            .unwrap();
        workspace
            .route_message(child, sibling, "connected".into(), None)
            .unwrap();
    }

    #[test]
    fn root_god_can_report_to_abraxas_and_completion_rises_automatically() {
        let temp = super::super::tests::Temp::new("hierarchy-upward");
        let mut workspace = temp.workspace();
        let catalogue = kaos_universe::universe_dir_in(&temp.0);

        let receipt = workspace
            .apply_manager(
                0,
                &json!({"op":"abraxas.message","kind":"question","message":"Choose the safe rollout window?"}),
            )
            .unwrap()
            .unwrap();
        assert_eq!(receipt["to"], "Abraxas");
        let explicit = kaos_universe::upward::drain(&catalogue)
            .into_iter()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(explicit.kind, "question");
        assert!(explicit.text.contains("safe rollout"));

        workspace
            .report_completion(0, "Release verified: 17 checks passed.", "done")
            .unwrap();
        let completed = kaos_universe::upward::drain(&catalogue)
            .into_iter()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(completed.kind, "update");
        assert!(completed.text.contains("17 checks passed"));
    }

    #[test]
    fn hierarchy_descendants_can_reply_to_ancestor_managers_without_peer_links() {
        let temp = super::super::tests::Temp::new("hierarchy-ancestor-messages");
        let mut workspace = temp.workspace();
        let manager = spawn(&mut workspace, 0, "manager");
        let child = spawn(&mut workspace, manager, "manager");
        let worker = spawn(&mut workspace, child, "worker");
        let other_manager = spawn(&mut workspace, 0, "manager");

        let request = workspace
            .apply_manager(
                manager,
                &json!({"op":"agent.message","agent":worker,"message":"Send supporting evidence"}),
            )
            .unwrap()
            .unwrap();
        let reply = workspace
            .apply_peer(
                worker,
                &json!({"op":"agent.message","agent":manager,"message":"Verified evidence","reply_to":request["message"]}),
            )
            .unwrap();
        assert_eq!(reply["from"], worker);
        assert_eq!(reply["agent"], manager);
        assert_eq!(
            workspace.network.messages[&reply["message"].as_u64().unwrap()].reply_to,
            request["message"].as_u64()
        );
        workspace
            .apply_peer(
                worker,
                &json!({"op":"agent.message","agent":manager,"message":"Additional evidence"}),
            )
            .unwrap();
        assert!(workspace.network.links.is_empty());
        assert!(workspace
            .apply_peer(
                worker,
                &json!({"op":"agent.message","agent":other_manager,"message":"Cross-branch evidence","reply_to":request["message"]}),
            )
            .unwrap_err()
            .contains("not connected"));
        assert!(workspace
            .apply_manager(
                other_manager,
                &json!({"op":"agent.message","agent":worker,"message":"Cross-branch request"}),
            )
            .unwrap()
            .unwrap_err()
            .contains("not connected"));
    }

    #[test]
    fn hierarchy_reports_and_launch_decisions_go_to_immediate_parent() {
        let temp = super::super::tests::Temp::new("hierarchy-reports");
        let mut workspace = temp.workspace();
        let manager = spawn(&mut workspace, 0, "manager");
        let worker = spawn(&mut workspace, manager, "worker");
        for agent in workspace.agents.values_mut() {
            agent.queue.clear();
        }
        workspace
            .report_completion(worker, "verified result", "done")
            .unwrap();
        assert_eq!(workspace.agents[&manager].queue.len(), 1);
        assert!(workspace.agents[&0].queue.is_empty());
        assert_eq!(
            workspace.messages.last().unwrap()["to"],
            format!("agent/{manager}")
        );
        let launch = workspace
            .launches
            .iter()
            .find(|l| l.request["agent"] == worker)
            .unwrap()
            .id;
        workspace
            .finish_launch(launch, false, &mut runs::Desk::default())
            .unwrap();
        assert_eq!(
            workspace.agents[&manager].queue.len(),
            1,
            "cancellation is recorded without another billed turn"
        );
        assert_eq!(
            workspace.messages.last().unwrap()["to"],
            format!("agent/{manager}")
        );
        assert_eq!(workspace.messages.last().unwrap()["status"], "cancelled");
        assert!(workspace.agents[&0].queue.is_empty());
        workspace
            .report_completion(manager, "reviewed child evidence", "done")
            .unwrap();
        assert_eq!(workspace.agents[&0].queue.len(), 1);
        workspace.control_agent(manager, "stop").unwrap();
        workspace
            .report_completion(worker, "cancelled", "stopped")
            .unwrap();
        assert!(
            workspace.branch_held(manager),
            "a child report cannot resume a stopped manager"
        );
    }

    #[test]
    fn hierarchy_pause_stop_and_hold_gate_launches_and_revoke_snapshot_channels() {
        let temp = super::super::tests::Temp::new("hierarchy-lifecycle");
        let mut workspace = temp.workspace();
        let manager = spawn(&mut workspace, 0, "manager");
        let worker = spawn(&mut workspace, manager, "worker");
        workspace.control_agent(worker, "pause").unwrap();
        workspace.control_agent(manager, "pause").unwrap();
        workspace.control_agent(manager, "resume").unwrap();
        assert!(
            workspace.agents[&worker].paused,
            "ancestor resume preserves a local pause"
        );
        workspace.control_agent(worker, "resume").unwrap();
        workspace.control_agent(manager, "pause").unwrap();
        workspace.auto = true;
        workspace.enabled = true;
        let mut desk = runs::Desk::default();
        workspace.start_ready().unwrap();
        workspace.dispatch_auto(&mut desk).unwrap();
        assert_eq!(workspace.active_count(), 0);
        let launch = workspace.launches[1].id;
        assert!(workspace.finish_launch(launch, true, &mut desk).is_err());
        assert_eq!(workspace.launches[1].status, "pending");
        workspace.control_agent(manager, "resume").unwrap();
        workspace.enabled = false;
        workspace.start_ready().unwrap();
        workspace.dispatch_auto(&mut desk).unwrap();
        assert_eq!(workspace.active_count(), 0, "workspace Hold beats Auto");
        let root_channel = temp.0.join("root/requests");
        let child_channel = temp.0.join("child/requests");
        atomic_write(
            &root_channel.join("stop.json"),
            &json!({"op":"agent.control","agent":manager,"action":"stop"}).to_string(),
        )
        .unwrap();
        atomic_write(
            &child_channel.join("spawn.json"),
            &json!({"op":"agent.spawn","name":"must not spawn","task":"held"}).to_string(),
        )
        .unwrap();
        workspace.request_dir = Some(root_channel);
        workspace
            .worker_requests
            .insert(manager, child_channel.clone());
        workspace.agents.get_mut(&manager).unwrap().current = Some(999);
        workspace.enabled = true;
        workspace.drain_requests();
        assert_eq!(workspace.agents.len(), 3);
        assert!(
            child_channel.join("spawn.json").exists(),
            "revoked snapshot channel is never claimed"
        );
        assert!(workspace.branch_held(worker));
        assert!(workspace.launches.iter().all(|l| l.status == "cancelled"));
        assert!(workspace.agents[&worker].queue.is_empty());
        assert!(!workspace.worker_requests.contains_key(&manager));
        workspace.agents.get_mut(&manager).unwrap().current = None;
        workspace.save().unwrap();
        drop(workspace);
        assert!(
            temp.workspace().branch_held(worker),
            "Stop persists across reopen"
        );
    }

    #[test]
    fn hierarchy_stopped_root_holds_global_auto_launches_until_explicit_resume() {
        let temp = super::super::tests::Temp::new("hierarchy-root-stop");
        let mut workspace = temp.workspace();
        workspace
            .queue_launch(json!({"op":"run.start","source":"(+ 1 2)"}))
            .unwrap();
        workspace.control_agent(0, "stop").unwrap();
        workspace.set_auto(true);
        let mut desk = runs::Desk::default();
        workspace.dispatch_auto(&mut desk).unwrap();
        assert!(desk.runs.is_empty());
        assert_eq!(workspace.launches[0].status, "pending");
        assert!(workspace.branch_held(0));
        workspace.control_agent(0, "resume").unwrap();
        assert!(!workspace.branch_held(0));
    }
}
