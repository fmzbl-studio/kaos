//! Opening a workspace must never hold the window's event loop hostage.
//!
//! Nor must it wait for a background host: a God whose lock a host holds —
//! for the whole of every turn it runs — opens at once as a hosted live view
//! (see `hosted.rs`) instead of queueing for a lock that is free only for
//! milliseconds between turns.
use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone, PartialEq, Eq)]
enum Target {
    Root(PathBuf),
    Latest(PathBuf),
}

struct Request {
    target: Target,
    focus: bool,
}

/// Load one workspace at a time, bounding peak memory during mass wakes.
#[derive(Default)]
pub(crate) struct Openings {
    queued: VecDeque<Request>,
    active: Option<(Request, Receiver<Result<Workspace, String>>)>,
}

impl Openings {
    fn enqueue(&mut self, target: Target, focus: bool) {
        if let Some(request) = self
            .active
            .as_mut()
            .map(|(request, _)| request)
            .filter(|request| request.target == target)
        {
            request.focus |= focus;
        } else if let Some(request) = self.queued.iter_mut().find(|r| r.target == target) {
            request.focus |= focus;
        } else {
            self.queued.push_back(Request { target, focus });
        }
    }
}

impl crate::Editor {
    pub(crate) fn queue_god_open(&mut self, root: &Path, focus: bool) {
        if let Some(id) = self.god_tab(root) {
            if focus {
                self.tabs.select(id);
            }
            return;
        }
        self.god_openings
            .enqueue(Target::Root(root.to_path_buf()), focus);
        if focus {
            self.notice = Some("Opening God…".into());
        }
    }

    pub(super) fn queue_latest_god(&mut self) {
        self.god_openings
            .enqueue(Target::Latest(self.cwd.clone()), true);
        self.notice = Some("Opening God…".into());
    }

    pub(super) fn poll_god_openings(&mut self, ctx: &egui::Context) {
        if let Some((_, receiver)) = &self.god_openings.active {
            let result = match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err("God workspace loader stopped unexpectedly".into()))
                }
            };
            if let Some(result) = result {
                let (request, _) = self.god_openings.active.take().unwrap();
                match result {
                    Ok(mut workspace) => {
                        // An owner clears a stale want-open mark of its own;
                        // a hosted view leaves the host's God as it found it.
                        if workspace.owns() {
                            if let Target::Root(root) = &request.target {
                                kaos_universe::workspace::unwant_open(root);
                            }
                        }
                        workspace.migrate_run_ownership(&mut self.runs);
                        let active = self.tabs.active_id();
                        self.tabs.open("god", crate::Pane::God(Box::new(workspace)));
                        if !request.focus {
                            if let Some(active) = active {
                                self.tabs.select(active);
                            }
                        }
                        if self.notice.as_deref() == Some("Opening God…") {
                            self.notice = None;
                        }
                        let pending = std::mem::take(&mut self.pending_god_operations);
                        for operation in pending {
                            match self.apply_app_operation(ctx, &operation) {
                                Ok(result) => {
                                    self.notice = Some(format!(
                                        "{}: {}",
                                        operation["op"].as_str().unwrap_or("God operation"),
                                        result
                                    ));
                                }
                                Err(error) => {
                                    self.notice = Some(format!(
                                        "{} failed after opening God: {error}",
                                        operation["op"].as_str().unwrap_or("God operation")
                                    ));
                                }
                            }
                        }
                    }
                    Err(error) => self.notice = Some(error),
                }
            }
        }
        if self.god_openings.active.is_none() {
            while let Some(request) = self.god_openings.queued.pop_front() {
                if let Target::Root(root) = &request.target {
                    if let Some(id) = self.god_tab(root) {
                        if request.focus {
                            self.tabs.select(id);
                        }
                        continue;
                    }
                }
                let target = request.target.clone();
                let (sender, receiver) = mpsc::channel();
                let repaint = ctx.clone();
                let spawned =
                    std::thread::Builder::new()
                        .name("god-open".into())
                        .spawn(move || {
                            let result = (|| {
                                let mut workspace = match target {
                                    Target::Root(root) => Workspace::open_root_or_hosted(&root)?,
                                    Target::Latest(cwd) => Workspace::open_or_hosted(&cwd)?,
                                };
                                // Prepare the archive before handing it to the UI. Loading
                                // alone off-thread would merely postpone the first freeze.
                                // A hosted view publishes nothing: that is its host's.
                                workspace.refresh_gods(true);
                                workspace.publish_context(&BTreeMap::new())?;
                                workspace.refresh_at = Instant::now();
                                Ok(workspace)
                            })();
                            let _ = sender.send(result);
                            repaint.request_repaint();
                        });
                match spawned {
                    Ok(_) => self.god_openings.active = Some((request, receiver)),
                    Err(error) => self.notice = Some(format!("Could not open God: {error}")),
                }
                break;
            }
        }
        if self.god_openings.active.is_some() || !self.god_openings.queued.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn god_operation_is_retained_while_latest_workspace_opens() {
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let ctx = crate::test_context();

        let result = editor
            .apply_app_operation(&ctx, &serde_json::json!({"op":"universe.state"}))
            .expect("a no-workspace operation is queued while God opens");

        assert_eq!(result["status"], "opening");
        assert_eq!(result["operation"], "universe.state");
        assert_eq!(editor.pending_god_operations.len(), 1);
        assert_eq!(editor.god_openings.queued.len(), 1);
    }

    #[test]
    fn hosted_universe_writes_are_queued_for_the_background_host() {
        let god = HostedGod::new("hosted-universe-writes");
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let ctx = crate::test_context();
        open_now(&mut editor, &ctx, &god.root);
        let workspace = workspace(&mut editor, &god.root);
        assert!(!workspace.owns());
        workspace.universe.auto = true;

        let decree = workspace
            .apply_universe(&serde_json::json!({
                "op":"universe.decree",
                "name":"hosted-test",
                "text":"The host applies this law."
            }))
            .expect("hosted decree is routed");
        assert_eq!(decree["status"], "queued_for_host");

        let remembered = workspace
            .apply_universe(&serde_json::json!({
                "op":"universe.remember",
                "subject":"hosted-test",
                "verb":"verified",
                "object":"routing",
                "text":"the hosted control path"
            }))
            .expect("hosted memory write is routed");
        assert_eq!(remembered["status"], "queued_for_host");

        let cast = workspace
            .apply_universe(&serde_json::json!({
                "op":"universe.cast",
                "source":"((remember \"hosted-cast\" \"verified\" \"routing\"))"
            }))
            .expect("hosted cast is routed");
        assert_eq!(cast["status"], "queued_for_host");

        let realm = workspace.universe.realm(&workspace.gods_store());
        let rites = kaos_universe::delivery::collect(&realm.inbox_dir());
        assert_eq!(rites.len(), 3);
        assert!(rites.iter().any(|rite| matches!(rite, kaos_universe::Rite::Decree { law, .. } if law.name == "hosted-test")));
        assert!(rites.iter().any(|rite| matches!(rite, kaos_universe::Rite::Remember { subject, .. } if subject == "hosted-test")));
        assert!(rites.iter().any(|rite| matches!(rite, kaos_universe::Rite::Remember { subject, .. } if subject == "hosted-cast")));
    }

    #[test]
    fn slow_open_does_not_block_frames_or_queue_duplicate_loads() {
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let root = PathBuf::from("/pending-god-test");
        let target = Target::Root(root.clone());
        let (sender, receiver) = mpsc::channel();
        editor.god_openings.active = Some((
            Request {
                target,
                focus: false,
            },
            receiver,
        ));
        editor.queue_god_open(&root, false);
        editor.queue_god_open(&root, true);
        let ctx = crate::test_context();
        let before = Instant::now();
        for _ in 0..5 {
            editor.poll_god_openings(&ctx);
        }
        assert!(before.elapsed() < Duration::from_secs(1));
        assert!(editor.god_openings.queued.is_empty());
        assert!(editor.god_openings.active.as_ref().unwrap().0.focus);
        assert!(editor
            .tabs
            .iter()
            .all(|t| !matches!(t.content, crate::Pane::God(_))));
        sender.send(Err("test load failure".into())).unwrap();
        editor.poll_god_openings(&ctx);
        assert_eq!(editor.notice.as_deref(), Some("test load failure"));
        assert!(editor.god_openings.active.is_none());
    }

    /// A God as a background host holds it mid-turn: being 0 is `running`
    /// under a live process that is not this one, and the God's lock is held
    /// through another open file description — flock locks belong to the
    /// description, so this contends with the window exactly as the host's
    /// process does.
    struct HostedGod {
        _temp: super::super::tests::Temp,
        root: PathBuf,
        host: std::process::Child,
        lock: Option<std::fs::File>,
    }

    impl HostedGod {
        fn new(name: &str) -> Self {
            let temp = super::super::tests::Temp::new(name);
            let mut workspace = temp.workspace();
            let id = workspace
                .spawn(&serde_json::json!({"name":"Ledger","task":"keep the books"}))
                .unwrap()["agent"]
                .as_u64()
                .unwrap();
            assert_eq!(id, 1);
            workspace.dirty = true;
            workspace.save().unwrap();
            let root = workspace.root.clone();
            drop(workspace);
            let host = std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .unwrap();
            let path = root.join("workspace.json");
            let mut state: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            state["agents"][0]["status"] = "running".into();
            state["agents"][0]["runtime_pid"] = host.id().into();
            std::fs::write(&path, state.to_string()).unwrap();
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(root.join("workspace.lock"))
                .unwrap();
            lock.try_lock().unwrap();
            Self {
                _temp: temp,
                root,
                host,
                lock: Some(lock),
            }
        }

        /// The host's turn ends and it lets go of the God.
        fn release(&mut self) {
            let path = self.root.join("workspace.json");
            let mut state: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            state["agents"][0]["status"] = "done".into();
            state["agents"][0]["runtime_pid"] = serde_json::Value::Null;
            std::fs::write(&path, state.to_string()).unwrap();
            if let Some(lock) = self.lock.take() {
                lock.unlock().unwrap();
            }
            let _ = self.host.kill();
            let _ = self.host.wait();
        }

        fn fingerprint(&self) -> (Vec<u8>, std::time::SystemTime) {
            let path = self.root.join("workspace.json");
            (
                std::fs::read(&path).unwrap(),
                std::fs::metadata(&path).unwrap().modified().unwrap(),
            )
        }
    }

    impl Drop for HostedGod {
        fn drop(&mut self) {
            let _ = self.host.kill();
            let _ = self.host.wait();
        }
    }

    fn open_now(
        editor: &mut crate::Editor,
        ctx: &egui::Context,
        root: &Path,
    ) -> std::time::Duration {
        let began = Instant::now();
        editor.queue_god_open(root, true);
        while editor.god_tab(root).is_none() && began.elapsed() < Duration::from_secs(5) {
            editor.poll_god_openings(ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
        began.elapsed()
    }

    fn workspace<'a>(editor: &'a mut crate::Editor, root: &Path) -> &'a mut Workspace {
        let id = editor.god_tab(root).expect("the God has a tab");
        match editor.tabs.get_mut(id) {
            Some(crate::Pane::God(workspace)) => workspace,
            _ => panic!("not a God tab"),
        }
    }

    fn frame(ctx: &egui::Context, workspace: &mut Workspace, desk: &mut runs::Desk) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 820.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| workspace.ui(ui, Ink::load(), desk));
            },
        );
    }

    /// (a) A God whose lock a background host holds opens at once, hosted,
    /// with the beings its host wrote — not after the host's turn ends.
    #[test]
    fn a_god_its_host_holds_opens_at_once_as_a_live_view() {
        let god = HostedGod::new("hosted-open");
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let ctx = crate::test_context();
        let took = open_now(&mut editor, &ctx, &god.root);
        assert!(took < Duration::from_secs(1), "opened in {took:?}");
        let workspace = workspace(&mut editor, &god.root);
        assert!(!workspace.owns());
        assert_eq!(workspace.agents.len(), 2);
        assert_eq!(workspace.agents[&1].name, "Ledger");
        // The being the host is running reads as running, not interrupted.
        assert_eq!(workspace.agents[&0].status, "running");
        assert!(workspace.host_turn_name().is_some());
        // The person's ask leaves no mark that would stop the host.
        assert!(!kaos_universe::workspace::open_wanted(&god.root));
    }

    /// (b) A hosted view writes nothing its host owns, however long it is
    /// watched and whatever is clicked in it.
    #[test]
    fn a_hosted_view_never_writes_the_workspace() {
        let god = HostedGod::new("hosted-readonly");
        let before = god.fingerprint();
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let ctx = crate::test_context();
        open_now(&mut editor, &ctx, &god.root);
        let mut desk = runs::Desk::default();
        for face in [Face::Home, Face::Workspace, Face::Flow, Face::Workspace] {
            {
                let workspace = workspace(&mut editor, &god.root);
                workspace.face = face;
                frame(&ctx, workspace, &mut desk);
            }
            editor.poll_god(&ctx);
            std::thread::sleep(Duration::from_millis(150));
        }
        let workspace = workspace(&mut editor, &god.root);
        // Edits a view cannot save are refused and undone, not shown.
        assert!(workspace.obey(&Order::Hold(true)).is_err());
        assert!(workspace.obey(&Order::StopAll).is_err());
        workspace.stop_all();
        assert_eq!(
            workspace.agents[&0].status, "running",
            "stop was not pretended"
        );
        // An edit made in memory is undone from what the host wrote.
        let on_disk = workspace.enabled;
        let mark = workspace.model_mark();
        workspace.enabled = !on_disk;
        workspace
            .agents
            .get_mut(&1)
            .unwrap()
            .queue
            .push_back("unsaved".into());
        assert_ne!(workspace.model_mark(), mark);
        workspace.refuse_hosted_edit();
        assert_eq!(workspace.enabled, on_disk, "the edit was undone from disk");
        assert!(!workspace.agents[&1].queue.iter().any(|m| m == "unsaved"));
        assert_eq!(workspace.model_mark(), mark);
        frame(&ctx, workspace, &mut desk);
        assert!(workspace
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("Take over")));
        workspace.dirty = true;
        workspace.save().unwrap();
        drop(editor);
        assert_eq!(god.fingerprint(), before, "workspace.json was rewritten");
        assert!(!god.root.join("flow.json.tmp").exists());
    }

    /// (c) Take over: the host is asked to start nothing new, and the same
    /// tab becomes the owner the moment the lock frees.
    #[test]
    fn take_over_upgrades_the_same_tab_once_the_lock_frees() {
        let mut god = HostedGod::new("hosted-take-over");
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let ctx = crate::test_context();
        open_now(&mut editor, &ctx, &god.root);
        let tab = editor.god_tab(&god.root).unwrap();
        {
            let workspace = workspace(&mut editor, &god.root);
            workspace.face = Face::Flow;
            workspace.take_over(&ctx);
            assert!(workspace.taking_over());
        }
        assert!(kaos_universe::workspace::open_wanted(&god.root));
        for _ in 0..5 {
            editor.poll_god(&ctx);
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            !workspace(&mut editor, &god.root).owns(),
            "the host still holds it"
        );
        god.release();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !workspace(&mut editor, &god.root).owns() && Instant::now() < deadline {
            editor.poll_god(&ctx);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(editor.god_tab(&god.root), Some(tab), "the same tab");
        let workspace = workspace(&mut editor, &god.root);
        assert!(workspace.owns());
        assert_eq!(workspace.face, Face::Flow, "the tab kept its view");
        assert_eq!(workspace.agents[&0].status, "done");
        assert!(!kaos_universe::workspace::open_wanted(&god.root));
        // Owned, the God is this window's: no one else can take the lock.
        assert!(gods::locked(&god.root));
    }

    /// (d) A message sent from a hosted view lands in the inbox the host
    /// drains between turns, and the view shows it queued once applied.
    #[test]
    fn a_message_from_a_hosted_view_reaches_the_hosts_inbox() {
        let god = HostedGod::new("hosted-message");
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let ctx = crate::test_context();
        open_now(&mut editor, &ctx, &god.root);
        {
            let workspace = workspace(&mut editor, &god.root);
            workspace.input = "Reconcile March.".into();
            workspace.submit_message(false).unwrap();
            assert!(workspace.input.is_empty());
            workspace.input = "Now.".into();
            assert!(
                workspace.submit_message(true).is_err(),
                "no interrupting a host's turn"
            );
        }
        // What the host's between-turn drain finds there, and applies.
        let inbox = god.root.join("universe").join("inbox");
        let rites = kaos_universe::delivery::collect(&inbox);
        assert_eq!(rites.len(), 1);
        match &rites[0] {
            kaos_universe::Rite::Charge { being, message, .. } => {
                assert_eq!(being, "0");
                assert_eq!(message, "Reconcile March.");
                kaos_universe::workspace::charge(&god.root, being, message).unwrap();
            }
            other => panic!("expected a charge, got {}", other.describe()),
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while !workspace(&mut editor, &god.root).agents[&0]
            .queue
            .iter()
            .any(|m| m == "Reconcile March.")
            && Instant::now() < deadline
        {
            editor.poll_god(&ctx);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(workspace(&mut editor, &god.root).agents[&0]
            .queue
            .iter()
            .any(|m| m == "Reconcile March."));
    }

    #[test]
    fn async_open_prepares_context_and_quiet_open_preserves_focus() {
        let temp = super::super::tests::Temp::new("async-open");
        let mut workspace = temp.workspace();
        workspace
            .agents
            .get_mut(&0)
            .unwrap()
            .session
            .push_with_trace(Role::Model, "kept answer", "kept trace");
        workspace.dirty = true;
        workspace.save().unwrap();
        let root = workspace.root.clone();
        drop(workspace);
        let session = Agent::session_path(&root, 0);
        let before = std::fs::metadata(&session).unwrap().modified().unwrap();
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let focus = editor.tabs.active_id();
        editor.queue_god_open(&root, false);
        editor.queue_god_open(&root, false);
        let ctx = crate::test_context();
        let deadline = Instant::now() + Duration::from_secs(10);
        while editor.god_tab(&root).is_none() && Instant::now() < deadline {
            editor.poll_god_openings(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let id = editor
            .god_tab(&root)
            .expect("background loader did not complete");
        assert_eq!(editor.tabs.active_id(), focus);
        assert_eq!(
            std::fs::metadata(&session).unwrap().modified().unwrap(),
            before
        );
        let Some(crate::Pane::God(workspace)) = editor.tabs.get(id) else {
            panic!()
        };
        assert_eq!(workspace.published_turns[&0], 1);
        assert_eq!(
            std::fs::read_to_string(root.join("context/agents/0/turns/000001-trace.txt")).unwrap(),
            "kept trace"
        );
        editor.queue_god_open(&root, true);
        assert_eq!(editor.tabs.active_id(), Some(id));
        assert!(editor.god_openings.queued.is_empty());
    }
}
