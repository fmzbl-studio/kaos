//! The selected being's own conversation and the output its host publishes.
//! Keys include the workspace path: agent 0 in two Gods is two conversations.
use super::*;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::SystemTime;

const LIVE_BYTES: u64 = 256 * 1024;
type Target = (PathBuf, u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum View {
    #[default]
    Conversation,
    Activity,
    Queued,
}

#[derive(Default)]
pub(super) struct Output {
    feed: Option<Feed>,
    reading: Option<Receiver<Feed>>,
    drafts: HashMap<Target, String>,
    raw: bool,
    view: View,
}

#[derive(Clone, Default)]
struct FileView {
    loaded: bool,
    stamp: Option<(u64, SystemTime)>,
    text: String,
    error: Option<String>,
}

impl FileView {
    fn refresh(&mut self, path: &Path, tail: bool) -> bool {
        let metadata = std::fs::metadata(path);
        let stamp = metadata
            .as_ref()
            .ok()
            .map(|m| (m.len(), m.modified().unwrap_or(std::time::UNIX_EPOCH)));
        if self.loaded && self.stamp == stamp && self.error.is_none() {
            return false;
        }
        self.loaded = true;
        self.stamp = stamp;
        self.error = None;
        let read = || -> std::io::Result<String> {
            let mut file = std::fs::File::open(path)?;
            let length = file.metadata()?.len();
            let start = if tail {
                length.saturating_sub(LIVE_BYTES)
            } else {
                0
            };
            file.seek(SeekFrom::Start(start))?;
            let mut bytes = Vec::new();
            // Limit a live file even if it grows after metadata was read.
            file.take(if tail { LIVE_BYTES } else { length })
                .read_to_end(&mut bytes)?;
            if start > 0 {
                if let Some(newline) = bytes.iter().position(|b| *b == b'\n') {
                    bytes.drain(..=newline);
                }
            }
            let text = String::from_utf8_lossy(&bytes);
            Ok(if start > 0 {
                format!("Earlier live output is omitted from this view.\n{text}")
            } else {
                text.into_owned()
            })
        };
        match read() {
            Ok(text) => self.text = text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => self.text.clear(),
            Err(error) => {
                self.text.clear();
                self.error = Some(format!("Could not read {}: {error}", path.display()));
            }
        }
        true
    }
}

#[derive(Clone)]
struct Feed {
    target: Target,
    checked: Option<Instant>,
    session: FileView,
    state: FileView,
    host: FileView,
    live: FileView,
    turns: Arc<Vec<Turn>>,
    status: Arc<Value>,
    runtime: Value,
    lines: Arc<Vec<String>>,
    error: Option<String>,
}

impl Feed {
    fn new(target: Target) -> Self {
        Self {
            target,
            checked: None,
            session: FileView::default(),
            state: FileView::default(),
            host: FileView::default(),
            live: FileView::default(),
            turns: Arc::default(),
            status: Arc::new(Value::Null),
            runtime: Value::Null,
            lines: Arc::default(),
            error: None,
        }
    }

    fn refresh(&mut self, now: Instant) {
        if self
            .checked
            .is_some_and(|at| now.saturating_duration_since(at) < RESYNC)
        {
            return;
        }
        self.checked = Some(now);
        let (root, agent) = &self.target;
        let base = root.join("context").join("agents").join(agent.to_string());
        if self.session.refresh(
            &root.join("sessions").join(format!("{agent}.session")),
            false,
        ) {
            self.error = None;
            self.turns = if self.session.text.is_empty() {
                Arc::default()
            } else {
                match kaos_core::sessions::Session::decode(&self.session.text) {
                    Ok(session) => Arc::new(
                        session
                            .turns
                            .into_iter()
                            .map(|turn| Turn {
                                from_user: turn.role == kaos_core::sessions::Role::User,
                                text: turn.text,
                                trace: turn.trace,
                                at: turn.at,
                            })
                            .collect(),
                    ),
                    Err(error) => {
                        self.error = Some(format!("Could not read this conversation: {error}"));
                        Arc::default()
                    }
                }
            };
            self.session.text = String::new();
        }
        if self.state.refresh(&base.join("status.json"), false) {
            self.status = Arc::new(serde_json::from_str(&self.state.text).unwrap_or(Value::Null));
            self.state.text = String::new();
        }
        if self
            .host
            .refresh(&root.join("context/workspace.json"), false)
        {
            self.runtime = serde_json::from_str(&self.host.text).unwrap_or(Value::Null);
        }
        if self.live.refresh(&base.join("live.txt"), true) {
            self.lines = Arc::new(self.live.text.lines().map(str::to_string).collect());
        }
    }

    fn host_live(&self, now: u64) -> bool {
        self.runtime["observed_at"]
            .as_u64()
            .is_some_and(|at| now.saturating_sub(at) <= 10_000)
            && self.runtime["host_pid"]
                .as_u64()
                .and_then(|pid| u32::try_from(pid).ok())
                .is_some_and(kaos_core::processes::pid_alive)
    }
}

impl Output {
    fn select(&mut self, target: Target, now: Instant, wake: Option<&egui::Context>) -> &Feed {
        if self.feed.as_ref().is_none_or(|feed| feed.target != target) {
            self.feed = Some(Feed::new(target.clone()));
        }
        if let Some(reading) = &self.reading {
            match reading.try_recv() {
                Ok(feed) => {
                    self.reading = None;
                    if feed.target == target {
                        self.feed = Some(feed);
                    }
                }
                Err(TryRecvError::Disconnected) => self.reading = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let feed = self.feed.as_ref().unwrap();
        if self.reading.is_none()
            && feed
                .checked
                .is_none_or(|at| now.saturating_duration_since(at) >= RESYNC)
        {
            // Only one read may be in flight. Switching targets immediately
            // clears the visible data; a late result cannot enter another chat.
            let mut next = feed.clone();
            let wake = wake.cloned();
            let (sender, receiver) = channel();
            self.reading = Some(receiver);
            std::thread::spawn(move || {
                next.refresh(now);
                let _ = sender.send(next);
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            });
        }
        self.feed.as_ref().unwrap()
    }

    pub(super) fn turns(
        &mut self,
        root: &Path,
        agent: u64,
        wake: Option<&egui::Context>,
    ) -> Arc<Vec<Turn>> {
        self.select((root.to_path_buf(), agent), Instant::now(), wake)
            .turns
            .clone()
    }

    #[cfg(test)]
    fn ready(&mut self, target: Target) -> &Feed {
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            if self
                .select(target.clone(), Instant::now(), None)
                .checked
                .is_some()
            {
                break;
            }
            assert!(Instant::now() < until, "output read did not finish");
            std::thread::sleep(Duration::from_millis(1));
        }
        self.feed.as_ref().unwrap()
    }
}

impl Studio {
    pub(super) fn isolated_output_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let found = self
            .trail
            .god
            .as_ref()
            .and_then(|god| self.world.gods.iter().find(|found| &found.id == god))
            .cloned();
        let Some(found) = found else {
            ui.heading("Output & chat");
            ui.label("Choose a God or agent to see its own conversation and live output.");
            let universe = self.trail.universe.as_deref();
            let gods: Vec<_> = self
                .world
                .gods
                .iter()
                .filter(|god| universe.is_none_or(|u| god.universe == u))
                .cloned()
                .collect();
            let mut selected = None;
            egui::ScrollArea::vertical()
                .min_scrolled_height(0.0)
                .show(ui, |ui| {
                    for god in gods {
                        if ui.button(format!("{} · God", god.name)).clicked() {
                            selected = Some(Key::God(god.id.clone()));
                        }
                        for being in god.beings.iter().filter(|being| being.id != 0) {
                            if ui
                                .button(format!("{} / {} · {}", god.name, being.name, being.status))
                                .clicked()
                            {
                                selected = Some(Key::Being(god.id.clone(), being.id));
                            }
                        }
                    }
                });
            if let Some(key) = selected {
                self.walk_to(&key);
                self.selected = Some(key);
                self.view_dirty = true;
            }
            return;
        };
        let agent = self.trail.agent.unwrap_or(0);
        let Some(being) = found.being(&agent.to_string()).cloned() else {
            ui.label("This being is no longer in the workspace.");
            return;
        };
        // A local or inherited pause outranks the saved status text. Older
        // workspaces labelled paused work as interrupted on reopening.
        let mut next = Some(agent);
        let mut blocker = None;
        for _ in 0..=found.beings.len() {
            let Some(id) = next else {
                break;
            };
            let Some(member) = found.beings.iter().find(|member| member.id == id) else {
                break;
            };
            if member.paused
                || member.held
                || matches!(member.status.as_str(), "paused" | "stopped")
            {
                blocker = Some((member.id, member.name.clone()));
                break;
            }
            next = member.manager;
        }
        let target = (found.root.clone(), agent);
        let feed = self
            .output
            .select(target.clone(), Instant::now(), Some(ui.ctx()));
        if feed.checked.is_none() {
            crate::kit::spinner(ui);
            ui.label("Loading this conversation…");
        }
        let turns = feed.turns.clone();
        let lines = feed.lines.clone();
        let host_live = feed.host_live(kaos_universe::stamp());
        let turn = feed.status["turn"].clone();
        let status = turn["state"]
            .as_str()
            .or(feed.status["status"].as_str())
            .unwrap_or(&being.status)
            .to_string();
        // Keep the published queue shared with the reader. Large backlogs
        // must not be copied or rendered on every conversation frame.
        let published = feed.status.clone();
        let queue = published["queued"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let queued = feed.status["queued"]
            .as_array()
            .map_or(being.queued, Vec::len);
        let active = matches!(
            status.as_str(),
            "running" | "queued" | "paused" | "permission" | "awaiting confirmation"
        );
        let last_output = feed.live.stamp.map(|(_, time)| time);
        let errors: Vec<_> = [
            feed.error.as_ref(),
            feed.session.error.as_ref(),
            feed.state.error.as_ref(),
            feed.host.error.as_ref(),
            feed.live.error.as_ref(),
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
        ui.ctx().request_repaint_after(RESYNC);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} · Output & chat", being.name));
            if ui.small_button("Details").clicked() {
                self.show(Face::Workspace, Some(Inspector::Detail));
            }
            if ui.small_button("Open workspace").clicked() {
                self.requests.push(Request::OpenGod(found.root.clone()));
            }
        });
        ui.label(format!("{} / {} · {}", found.name, being.name, being.role))
            .on_hover_text(found.root.display().to_string());
        ui.horizontal_wrapped(|ui| {
            let shown = if host_live {
                status.clone()
            } else {
                format!("Last recorded status: {status}")
            };
            if host_live && status == "running" {
                crate::kit::spinner(ui);
            }
            ui.colored_label(
                if status == "failed" {
                    ink.danger
                } else {
                    ink.accent
                },
                shown,
            );
            if let Some(seconds) = turn["elapsed_secs"].as_u64() {
                ui.small(format!(
                    "Turn {}",
                    kaos_core::run_model::clock(Duration::from_secs(seconds))
                ));
            }
            ui.small(format!("{queued} queued"));
        });
        if let Some((id, name)) = blocker {
            ui.colored_label(ink.danger, format!("Work is waiting: {name} is paused or held. Queued instructions cannot run until that branch resumes."));
            if ui.small_button("Open blocking agent’s controls").clicked() {
                let key = Key::Being(found.id.clone(), id);
                self.walk_to(&key);
                self.selected = Some(key);
                self.inspector = Inspector::Detail;
                self.view_dirty = true;
            }
        }
        ui.small(if host_live {
            "Host responding · updates every 0.5 s".to_string()
        } else {
            "No recent host update. The saved status does not confirm that work is running."
                .to_string()
        });
        if let Some(at) = last_output {
            ui.small(format!(
                "Last output {}",
                crate::timestamp::seconds(
                    at.duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs(),
                )
            ));
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.output.view, View::Conversation, "Conversation");
            ui.selectable_value(&mut self.output.view, View::Activity, "Activity");
            ui.selectable_value(
                &mut self.output.view,
                View::Queued,
                format!("Queued ({queued})"),
            );
        });
        if self.output.view == View::Activity {
            ui.checkbox(&mut self.output.raw, "Raw output");
        }
        let mut send = false;
        egui::TopBottomPanel::bottom(ui.id().with(("being-output-composer", &target)))
            .resizable(false)
            .show_inside(ui, |ui| {
                let draft = self.output.drafts.entry(target.clone()).or_default();
                let edit = ui.add(
                    egui::TextEdit::multiline(draft)
                        .id_salt(("being-output-draft", &target))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text(format!("Message {}…", being.name)),
                );
                let shortcut = edit.has_focus()
                    && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
                ui.horizontal_wrapped(|ui| {
                    send = (ui
                        .add_enabled(
                            !draft.trim().is_empty(),
                            egui::Button::new(if active { "Queue message" } else { "Send" }),
                        )
                        .clicked()
                        || shortcut)
                        && !draft.trim().is_empty();
                    ui.small(if active {
                        "Sent as its next turn · Ctrl+Enter"
                    } else {
                        "Ctrl+Enter to send"
                    });
                });
            });
        let raw = self.output.raw;
        let view = self.output.view;
        crate::pinned_scroll(
            ui,
            egui::ScrollArea::vertical()
                .id_salt(("being-output-transcript", &target, view))
                .min_scrolled_height(0.0)
                .auto_shrink([false, false])
                .stick_to_bottom(true),
            |ui| {
                ui.set_max_width(ui.available_width());
                for error in &errors {
                    ui.colored_label(ink.danger, error);
                }
                if view == View::Conversation {
                    if turns.is_empty() {
                        ui.label("No saved messages yet.");
                    }
                    let width = ui.available_width();
                    crate::lazy::rows(
                        ui,
                        ("being-output-turns", &target),
                        turns.len(),
                        |n| {
                            crate::lazy::key_of((
                                n,
                                turns[n].at,
                                turns[n].text.len(),
                                turns[n].trace.len(),
                                crate::prose::pretty(),
                            ))
                        },
                        |n| crate::lazy::estimate_len(turns[n].text.len(), width) + 25.0,
                        |ui, n| {
                            let turn = &turns[n];
                            ui.push_id((&target, n), |ui| {
                                ui.add_space(8.0);
                                if turn.from_user {
                                    crate::god::render::person_message(
                                        ui,
                                        &turn.text,
                                        ink,
                                        &crate::timestamp::seconds(turn.at),
                                    );
                                } else {
                                    if !turn.trace.is_empty() {
                                        ui.collapsing("Work trace", |ui| {
                                            let lines: Vec<_> =
                                                turn.trace.lines().map(str::to_string).collect();
                                            crate::god::render::stream(
                                                ui,
                                                &lines,
                                                ink,
                                                "being-saved-trace",
                                            );
                                        });
                                    }
                                    crate::god::render::reply_message(
                                        ui,
                                        &turn.text,
                                        ink,
                                        Some((&being.name, ink.accent)),
                                        Some(&crate::timestamp::seconds(turn.at)),
                                    );
                                }
                                if ui.small_button("Copy message").clicked() {
                                    ui.ctx().copy_text(turn.text.clone());
                                }
                            });
                        },
                    );
                }
                if view == View::Activity {
                    ui.strong(if host_live && active {
                        "Current turn"
                    } else {
                        "Last recorded output"
                    });
                    if lines.is_empty() {
                        ui.label(if status == "queued" {
                            "Waiting for the host to start this turn."
                        } else {
                            "No output has arrived from this turn yet."
                        });
                    } else if raw {
                        crate::paint_code_panel(ui, &lines.join("\n"), ink, ink.faint);
                    } else {
                        crate::god::render::stream(ui, &lines, ink, "being-live-output");
                    }
                }
                if view == View::Queued {
                    ui.strong("Queued messages");
                    if queue.is_empty() {
                        ui.label("No queued messages.");
                    }
                    let width = ui.available_width();
                    crate::lazy::rows(
                        ui,
                        ("being-queued-messages", &target),
                        queue.len(),
                        |index| crate::lazy::key_of((index, queue[index].as_str())),
                        |index| {
                            crate::lazy::estimate_len(
                                queue[index].as_str().unwrap_or_default().len(),
                                width,
                            )
                        },
                        |ui, index| {
                            if let Some(message) = queue[index].as_str() {
                                ui.push_id(("being-queued-message", &target, index), |ui| {
                                    crate::god::render::person_message(
                                        ui,
                                        message,
                                        ink,
                                        &crate::timestamp::seconds(0),
                                    );
                                });
                            }
                        },
                    );
                }
            },
        );
        if send {
            self.send_output_message(&found, agent);
        }
    }

    fn send_output_message(&mut self, god: &kaos_universe::cosmos::God, agent: u64) {
        let target = (god.root.clone(), agent);
        let Some(draft) = self.output.drafts.get_mut(&target) else {
            return;
        };
        if draft.trim().is_empty() || god.being(&agent.to_string()).is_none() {
            return;
        }
        let message = std::mem::take(draft);
        self.cast(
            Rite::Charge {
                god: god.id.clone(),
                being: agent.to_string(),
                message,
            },
            &god.universe,
        );
        self.notice = Some("Message queued for delivery to this being.".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaos_core::sessions::{Role, Session};
    use kaos_universe::cosmos::{Being, God};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "kaos-output-{name}-{}-{}",
                std::process::id(),
                kaos_universe::stamp()
            ));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn god(&self, id: &str) -> Arc<God> {
            let root = self.0.join(id);
            let mut beings = Vec::new();
            for (agent, role) in [(0, "manager"), (1, "worker"), (2, "program")] {
                let marker = format!("{id}-agent-{agent}");
                let mut session = Session::new("sim", self.0.display().to_string());
                session.push(Role::User, format!("Request for {marker}"));
                session.push_with_trace(
                    Role::Model,
                    format!("Result from {marker}"),
                    format!("Trace of {marker}"),
                );
                kaos_universe::atomic_write(
                    &root.join(format!("sessions/{agent}.session")),
                    &session.encode(),
                )
                .unwrap();
                kaos_universe::atomic_write(&root.join(format!("context/agents/{agent}/live.txt")),
                    &format!("say      Live work for {marker}: checking the files and reporting progress as the work continues.")).unwrap();
                kaos_universe::atomic_write(&root.join(format!("context/agents/{agent}/status.json")),
                    &json!({"status":"running","turn":{"state":"running","elapsed_secs":25},"queued":[]}).to_string()).unwrap();
                beings.push(Being {
                    id: agent,
                    name: marker,
                    role: role.into(),
                    manager: (agent != 0).then_some(0),
                    task: "Check the project".into(),
                    status: "running".into(),
                    model: "sim".into(),
                    paused: false,
                    held: false,
                    queued: 0,
                    runtime_pid: None,
                    vigil: None,
                    tokens: Default::default(),
                });
            }
            kaos_universe::atomic_write(
                &root.join("context/workspace.json"),
                &json!({"host_pid":std::process::id(),"observed_at":kaos_universe::stamp()})
                    .to_string(),
            )
            .unwrap();
            Arc::new(God {
                id: id.into(),
                name: id.into(),
                root,
                cwd: self.0.clone(),
                universe: "origin".into(),
                beings,
                links: Vec::new(),
                programs: Vec::new(),
                auto: false,
                held: false,
                open: true,
                updated: 0,
            })
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_slow_output_read_never_blocks_selection_or_leaks_another_agents_turns() {
        let fixture = Fixture::new("slow-read");
        let alpha = fixture.god("alpha");
        let beta = fixture.god("beta");
        let path = alpha.root.join("sessions/0.session");
        std::fs::remove_file(&path).unwrap();
        assert!(std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let _ = std::fs::OpenOptions::new().write(true).open(path);
        });
        let mut output = Output::default();
        let start = Instant::now();
        assert!(output
            .select((alpha.root.clone(), 0), Instant::now(), None)
            .turns
            .is_empty());
        assert!(output
            .select((beta.root.clone(), 0), Instant::now(), None)
            .turns
            .is_empty());
        assert!(
            start.elapsed() < Duration::from_millis(250),
            "selection waited for disk I/O"
        );
        release.join().unwrap();
        let feed = output.ready((beta.root.clone(), 0));
        assert!(feed
            .turns
            .iter()
            .all(|turn| turn.text.contains("beta-agent-0")));
        assert_eq!(feed.turns.len(), 2);
    }

    #[test]
    fn output_selection_isolated_by_workspace_and_agent_and_keeps_drafts() {
        let fixture = Fixture::new("isolation");
        let alpha = fixture.god("alpha");
        let beta = fixture.god("beta");
        let mut output = Output::default();
        output
            .drafts
            .insert((alpha.root.clone(), 0), "draft for God".into());
        output
            .drafts
            .insert((alpha.root.clone(), 1), "draft for worker".into());
        output
            .drafts
            .insert((beta.root.clone(), 0), "draft for other God".into());
        for (god, agent) in [
            (&alpha, 0),
            (&alpha, 1),
            (&beta, 0),
            (&alpha, 2),
            (&alpha, 0),
        ] {
            let feed = output.ready((god.root.clone(), agent));
            let marker = format!("{}-agent-{agent}", god.id);
            assert_eq!(feed.turns.len(), 2);
            assert!(feed.turns.iter().all(|turn| turn.text.contains(&marker)));
            assert!(feed.lines.iter().all(|line| line.contains(&marker)));
            assert!(feed.host_live(kaos_universe::stamp()));
        }
        assert_eq!(output.drafts[&(alpha.root.clone(), 0)], "draft for God");
        assert_eq!(output.drafts[&(alpha.root.clone(), 1)], "draft for worker");
        assert_eq!(
            output.drafts[&(beta.root.clone(), 0)],
            "draft for other God"
        );
    }

    #[test]
    fn output_refreshes_live_work_completion_and_host_liveness() {
        let fixture = Fixture::new("refresh");
        let god = fixture.god("alpha");
        let now = Instant::now();
        let mut feed = Feed::new((god.root.clone(), 1));
        feed.refresh(now);
        assert!(feed.host_live(kaos_universe::stamp()));
        assert!(
            !feed.host_live(kaos_universe::stamp() + 20_000),
            "stale running status is not proof of work"
        );
        kaos_universe::atomic_write(
            &god.root.join("context/agents/1/live.txt"),
            "step      Running the next check",
        )
        .unwrap();
        feed.refresh(now + RESYNC);
        assert_eq!(&*feed.lines, &["step      Running the next check"]);
        let path = god.root.join("sessions/1.session");
        let mut session = Session::decode(&std::fs::read_to_string(&path).unwrap()).unwrap();
        session.push_with_trace(
            Role::Model,
            "Finished the checks",
            "step      All checks passed",
        );
        kaos_universe::atomic_write(&path, &session.encode()).unwrap();
        kaos_universe::atomic_write(
            &god.root.join("context/agents/1/status.json"),
            "{\"status\":\"done\",\"turn\":null,\"queued\":[]}",
        )
        .unwrap();
        std::fs::remove_file(god.root.join("context/agents/1/live.txt")).unwrap();
        feed.refresh(now + RESYNC * 2);
        assert!(
            feed.lines.is_empty(),
            "finished live work cannot linger into the next turn"
        );
        assert_eq!(feed.status["status"], "done");
        assert_eq!(feed.turns.last().unwrap().text, "Finished the checks");
        assert!(feed
            .turns
            .last()
            .unwrap()
            .trace
            .contains("All checks passed"));
    }

    #[test]
    fn output_limits_large_live_files_and_keeps_the_latest_activity() {
        let fixture = Fixture::new("large-live");
        let path = fixture.0.join("live.txt");
        let content = format!(
            "{}\nsay      Latest result stays visible",
            "older activity 四\n".repeat(30_000)
        );
        std::fs::write(&path, content).unwrap();
        let mut file = FileView::default();
        assert!(file.refresh(&path, true));
        assert!(file.text.len() <= LIVE_BYTES as usize + 100);
        assert!(file.text.starts_with("Earlier live output"));
        assert!(file.text.ends_with("Latest result stays visible"));
        assert!(!file.text.contains('\u{fffd}'));
        assert!(
            !file.refresh(&path, true),
            "unchanged streams are not decoded each frame"
        );
    }

    #[test]
    fn output_send_addresses_only_the_selected_being() {
        let fixture = Fixture::new("send");
        let god = fixture.god("alpha");
        let other = fixture.god("beta");
        let mut studio = Studio::open_in(fixture.0.join("studio"));
        studio
            .output
            .drafts
            .insert((god.root.clone(), 1), "Check the failing test".into());
        studio
            .output
            .drafts
            .insert((other.root.clone(), 1), "keep this draft".into());
        studio.send_output_message(&god, 1);
        let requests: Vec<_> = studio
            .requests
            .iter()
            .filter_map(|request| match request {
                Request::Cast(casting, _) => Some(casting),
                _ => None,
            })
            .collect();
        assert_eq!(requests.len(), 1);
        assert!(
            matches!(&requests[0].rites[..], [Rite::Charge { god, being, message }]
            if god == "alpha" && being == "1" && message == "Check the failing test")
        );
        assert!(studio.output.drafts[&(god.root.clone(), 1)].is_empty());
        assert_eq!(
            studio.output.drafts[&(other.root.clone(), 1)],
            "keep this draft"
        );
        studio.send_output_message(&god, 1);
        assert_eq!(
            studio.requests.len(),
            1,
            "empty messages are not dispatched"
        );
    }

    #[test]
    fn replies_stay_visible_with_a_large_queue_and_activity_has_its_own_view() {
        let fixture = Fixture::new("replies-not-queue");
        let god = fixture.god("alpha");
        let path = god.root.join("sessions/0.session");
        let mut session = Session::decode(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for n in 0..400 {
            session.push(Role::User, format!("Earlier assignment {n}"));
            session.push(Role::Model, format!("Earlier completed reply {n}"));
        }
        session.push(Role::User, "Latest assignment");
        session.push(Role::Model, "Latest completed reply");
        kaos_universe::atomic_write(&path, &session.encode()).unwrap();
        let queue: Vec<_> = (0..830)
            .map(|n| {
                format!(
                    "Waiting-message {n}: {}",
                    "Instructions for a future turn. ".repeat(8)
                )
            })
            .collect();
        kaos_universe::atomic_write(
            &god.root.join("context/agents/0/status.json"),
            &json!({"status":"running","turn":{"state":"running"},"queued":queue}).to_string(),
        )
        .unwrap();
        kaos_universe::atomic_write(
            &god.root.join("context/agents/0/live.txt"),
            &format!(
                "{}\nsay      Latest live progress",
                "step      Checking files\n".repeat(500)
            ),
        )
        .unwrap();
        let mut studio = Studio::open_in(fixture.0.join("studio"));
        studio.world.gods = vec![god.clone()];
        studio.trail = Trail::to_agent(&studio.open.id, "origin", &god.id, 0);
        studio.output.ready((god.root.clone(), 0));
        for width in [320.0, 700.0] {
            let ctx = crate::test_context();
            ctx.style_mut(|style| style.animation_time = 0.0);
            studio.output.view = View::Conversation;
            let render = |studio: &mut Studio, events: Vec<egui::Event>| {
                let mut output = None;
                for pass in 0..8 {
                    output = Some(ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, 800.0),
                            )),
                            events: if pass == 0 {
                                events.clone()
                            } else {
                                Vec::new()
                            },
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .show(ctx, |ui| studio.isolated_output_ui(ui, Ink::load()));
                        },
                    ));
                }
                output.unwrap()
            };
            let visible = |output: &egui::FullOutput, needle: &str| {
                output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Text(text) if text.galley.text().contains(needle)
                        && shape.clip_rect.intersects(text.galley.rect.translate(text.pos.to_vec2()))))
            };
            let click = |output: &egui::FullOutput, label: &str| {
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            let rect = text.galley.rect.translate(text.pos.to_vec2());
                            shape.clip_rect.contains_rect(rect).then_some(rect.center())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing tab {label}"));
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerGone,
                ]
            };
            let mut output = render(&mut studio, Vec::new());
            assert!(
                visible(&output, "Latest completed reply"),
                "saved God answer hidden at {width}"
            );
            assert!(!visible(&output, "Waiting-message"));
            assert!(!visible(&output, "Latest live progress"));
            output = render(&mut studio, click(&output, "Queued (830)"));
            assert_eq!(studio.output.view, View::Queued);
            assert!(visible(&output, "Waiting-message"));
            assert!(!visible(&output, "Latest completed reply"));
            assert!(
                output
                    .shapes
                    .iter()
                    .filter(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains("Waiting-message")))
                    .count()
                    < 50,
                "the queue must render only the visible rows"
            );
            output = render(&mut studio, click(&output, "Activity"));
            assert_eq!(studio.output.view, View::Activity);
            assert!(visible(&output, "Latest live progress"));
            output = render(&mut studio, click(&output, "Conversation"));
            assert!(visible(&output, "Latest completed reply"));
        }
    }

    #[test]
    fn output_panel_shows_only_its_selected_being_and_wraps_in_a_narrow_view() {
        let fixture = Fixture::new("view");
        let alpha = fixture.god("alpha");
        let beta = fixture.god("beta");
        let mut studio = Studio::open_in(fixture.0.join("studio"));
        studio.world.gods = vec![alpha.clone(), beta.clone()];
        studio.output.view = View::Activity;
        let ctx = crate::test_context();
        let mut atlas = super::super::shot::Atlas::default();
        for (god, agent) in [(&alpha, 0), (&alpha, 1), (&beta, 0), (&alpha, 2)] {
            studio.trail = Trail::to_agent(&studio.open.id, "origin", &god.id, agent);
            studio.output.ready((god.root.clone(), agent));
            for width in [260.0, 500.0] {
                let mut output = None;
                for _ in 0..4 {
                    output = Some(ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, 800.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .show(ctx, |ui| studio.isolated_output_ui(ui, Ink::load()));
                        },
                    ));
                    atlas.absorb(output.as_ref().unwrap());
                }
                let output = output.unwrap();
                if let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") {
                    let dir = PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    super::super::shot::rasterise(&ctx, output.clone(), Ink::load(), &atlas)
                        .save_png(dir.join(format!("output-{}-{agent}-{width}.png", god.id)))
                        .unwrap();
                }
                let marker = format!("{}-agent-{agent}", god.id);
                let mut saw_live = false;
                let mut saw_send = false;
                for shape in output.shapes {
                    if let egui::Shape::Text(text) = shape.shape {
                        if text.galley.text() == "Queue message" {
                            saw_send = shape
                                .clip_rect
                                .contains_rect(text.galley.rect.translate(text.pos.to_vec2()));
                        }
                        if text.galley.text().contains("Live work for") {
                            saw_live = true;
                            assert!(text.galley.text().contains(&marker));
                            assert!(!text.galley.elided);
                            for row in &text.galley.rows {
                                let bounds = row.rect.translate(text.pos.to_vec2());
                                assert!(
                                    bounds.left() >= shape.clip_rect.left() - 1.0
                                        && bounds.right() <= shape.clip_rect.right() + 1.0,
                                    "live output is clipped at width {width}: {bounds:?}, {:?}",
                                    shape.clip_rect
                                );
                            }
                        }
                        for prefix in ["Request for ", "Result from ", "Trace of "] {
                            if text.galley.text().contains(prefix) {
                                assert!(
                                    text.galley.text().contains(&marker),
                                    "another being's message leaked into this view"
                                );
                            }
                        }
                    }
                }
                assert!(saw_live, "the current output is drawn for {marker}");
                assert!(saw_send, "the composer remains reachable at width {width}");
            }
        }
    }
}
