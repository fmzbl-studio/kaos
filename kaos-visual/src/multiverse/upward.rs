//! A durable handling queue for reports from Gods, shared by all Abraxas views.
use super::*;
use kaos_universe::upward::{self as mail, Message};

#[derive(Clone, PartialEq, Eq)]
struct PollKey {
    revision: Option<String>,
    directories: [Option<std::time::SystemTime>; 3],
    voice: bool,
    idle: bool,
    automatic: bool,
    active: Option<String>,
}

#[derive(Default)]
pub(super) struct Inbox {
    reports: Vec<(Message, Value)>,
    pub(super) reply_to: Option<String>,
    automatic: bool,
    auto_reply: bool,
    pub(super) active: Option<String>,
    // Only one window may dispatch a report. The worker has its own turn lock.
    dispatch: Option<std::fs::File>,
    /// The key the last landed scan was taken under, when it was taken, and
    /// whether it asked to be repeated soon.
    last_poll: Option<(PollKey, Instant, bool)>,
    /// The scan in flight. Reading every delivered report and its review is
    /// thousands of files, and retaining new ones opens Abraxas's whole
    /// conversation: on the window's thread that froze it for 43 s at a time
    /// with 3,105 reports, long enough for the desktop to offer to kill it.
    pub(super) scanning: Option<Receiver<Scan>>,
    hold_reading: Option<((String, String), Receiver<bool>)>,
    hold_checked: Option<((String, String), Instant, bool)>,
}

/// Everything one look at the report store needs, owned, so it can be taken
/// off the window's thread.
struct ScanJob {
    root: PathBuf,
    session_dir: PathBuf,
    voice: bool,
    idle: bool,
    automatic: bool,
    active: Option<String>,
    /// Reports the conversation already shows, by id.
    shown: std::collections::HashSet<String>,
    key: PollKey,
}

/// What a scan found, for the window to take up.
pub(super) struct Scan {
    key: PollKey,
    reports: Vec<(Message, Value)>,
    /// Reports not yet in the conversation: their text, sender and kind.
    fresh: Vec<(String, String, String)>,
    errors: Vec<String>,
    retry: bool,
}

/// How soon a scan that asked to be repeated is repeated. It was at once,
/// every half second: one report waiting on a busy turn lock re-read the
/// whole store twice a second for as long as the turn ran.
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// The blind re-read that catches writers which publish no revision token.
const RESCAN_AFTER: Duration = Duration::from_secs(60);
/// How many reports the God reports list lays out.
const REPORTS_SHOWN: usize = 200;

impl ScanJob {
    fn run(self) -> Scan {
        let ScanJob {
            root,
            session_dir,
            voice,
            idle,
            automatic,
            active,
            mut shown,
            key,
        } = self;
        let mut retry = false;
        let mut errors = Vec::new();
        let mut fresh = Vec::new();
        if voice {
            for result in mail::drain(&root) {
                if let Err(error) = result {
                    errors.push(format!("Could not read an upward message: {error}"));
                }
            }
        }
        // Never overwrite the session while its worker owns an older copy.
        // Taken only when something needs it, and only while Abraxas is idle,
        // so a turn the person starts mid-scan is not refused for a lock
        // held by a scan that had nothing to write.
        let mut session_lock: Option<Option<std::fs::File>> = None;
        let hold_session = |held: &mut Option<Option<std::fs::File>>| -> bool {
            held.get_or_insert_with(|| {
                (voice && idle)
                    .then(|| abraxas::schedule::turn_lock_now(&session_dir).ok())
                    .flatten()
            })
            .is_some()
        };
        let mut reports = Vec::new();
        let mut to_retain = Vec::new();
        for message in mail::delivered(&root) {
            let review_lock = voice
                .then(|| mail::lock_review_now(&root, &message.id).ok())
                .flatten();
            let mut state = mail::review(&root, &message.id);
            let original = state.clone();
            retry |= voice && review_lock.is_none();
            retry |= voice && idle && state["retained"] != true;
            if review_lock.is_some() {
                if shown.insert(message.id.clone()) {
                    fresh.push((
                        report_text(&message),
                        message.from_name.clone(),
                        message.kind.clone(),
                    ));
                }
                if state["retained"] != true && voice && idle {
                    to_retain.push(message.clone());
                }
                if state["status"] == "running" && active.as_deref() != Some(&message.id) && idle {
                    retry = true;
                    // The original window may have closed. Keep its response
                    // or expose interruption; never silently repeat a model turn.
                    if let Ok(_dispatch) =
                        abraxas::schedule::lock_now(&root.join("upward/dispatch.lock"))
                    {
                        if let Some(result) = state["result"]
                            .as_str()
                            .and_then(|path| std::fs::read_to_string(path).ok())
                            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                        {
                            record_result(&mut state, result);
                        } else if hold_session(&mut session_lock) {
                            state["status"] = json!("interrupted");
                            state["error"] = json!("The previous review stopped before a response was saved. Retry when ready.");
                        }
                    }
                }
                if automatic && state["status"] == "waiting" && mail::needs_review(&message.kind) {
                    state["status"] = json!("queued");
                    state["automatic"] = json!(true);
                }
                if state != original {
                    if let Err(error) = mail::save_review(&root, &message.id, &state) {
                        retry = true;
                        errors.push(error);
                    }
                }
            }
            reports.push((message, state));
        }
        // Keep the turn lock through this one save. Mark delivery only after
        // it succeeds; a crash between the save and flags is deduplicated by
        // the provenance IDs already retained in the conversation.
        if !to_retain.is_empty() && hold_session(&mut session_lock) {
            let mut chat = abraxas::Chat::open_in(&session_dir, abraxas::CHAT_ID);
            let mut retained: std::collections::HashSet<String> = chat
                .turns()
                .iter()
                .filter_map(|turn| report_id(&turn.text).map(str::to_string))
                .collect();
            let notices: Vec<String> = to_retain
                .iter()
                .filter(|message| retained.insert(message.id.clone()))
                .map(report_text)
                .collect();
            match chat.notices(&notices) {
                Ok(()) => {
                    for message in &to_retain {
                        let Ok(_lock) = mail::lock_review(&root, &message.id) else {
                            continue;
                        };
                        let mut state = mail::review(&root, &message.id);
                        state["retained"] = json!(true);
                        if let Err(error) = mail::save_review(&root, &message.id, &state) {
                            errors.push(format!("Could not retain a God report: {error}"));
                        } else if let Some((_, visible)) =
                            reports.iter_mut().find(|(seen, _)| seen.id == message.id)
                        {
                            *visible = state;
                        }
                    }
                }
                Err(error) => errors.push(format!("Could not retain God reports: {error}")),
            }
        }
        Scan {
            key,
            reports,
            fresh,
            errors,
            retry,
        }
    }
}

impl Studio {
    pub(super) fn collect_upward(&mut self) {
        self.land_upward_scan();
        if self.upward.scanning.is_some()
            || self.upward_checked.elapsed() < Duration::from_millis(500)
        {
            return;
        }
        self.upward_checked = Instant::now();
        let root = self.root();
        self.upward.automatic = mail::auto_review(&root);
        self.upward.auto_reply = mail::auto_reply(&root);
        let idle = !self.abraxas_active();
        // Check a tiny revision token and directory timestamps before reading
        // and locking the complete report history. The bounded fallback also
        // catches older writers that do not publish revision tokens.
        let key = PollKey {
            revision: mail::revision(&root),
            directories: ["inbox", "delivered", "reviews"].map(|leaf| {
                std::fs::metadata(root.join("upward").join(leaf))
                    .and_then(|meta| meta.modified())
                    .ok()
            }),
            voice: self.voice,
            idle,
            automatic: self.upward.automatic,
            active: self.upward.active.clone(),
        };
        // The revision token and the directories' timestamps catch every
        // real change at once (each review write renames a file into
        // `reviews/`). The blind fallback re-reads thousands of files, so it
        // runs once a minute, not every few seconds.
        if self
            .upward
            .last_poll
            .as_ref()
            .is_some_and(|(previous, at, retry)| {
                previous == &key && at.elapsed() < if *retry { RETRY_AFTER } else { RESCAN_AFTER }
            })
        {
            return;
        }
        let job = ScanJob {
            root,
            session_dir: self.oracle_session_dir.clone(),
            voice: self.voice,
            idle,
            automatic: self.upward.automatic,
            active: self.upward.active.clone(),
            shown: self
                .conversation
                .iter()
                .filter_map(|line| report_id(&line.text).map(str::to_string))
                .collect(),
            key,
        };
        let (send, receive) = channel();
        self.upward.scanning = Some(receive);
        let wake = self.wake.clone();
        let spawned = std::thread::Builder::new()
            .name("abraxas-reports".into())
            .spawn(move || {
                let _ = send.send(job.run());
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            });
        if spawned.is_err() {
            self.upward.scanning = None;
        }
    }

    /// Take up a report scan that has landed, if one has.
    fn land_upward_scan(&mut self) {
        let Some(scanning) = &self.upward.scanning else {
            return;
        };
        let scan = match scanning.try_recv() {
            Ok(scan) => scan,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.upward.scanning = None;
                return;
            }
        };
        self.upward.scanning = None;
        for (text, from_name, kind) in scan.fresh {
            // A report is not the answer to the running turn: leave that
            // turn's work trace attached to its eventual answer.
            self.remember_event(false, text);
            self.upward_attention = true;
            self.note(format!("{from_name} reported upward: {kind}"));
        }
        if let Some(error) = scan.errors.into_iter().last() {
            self.notice = Some(error);
        }
        // A report edited here while the scan was out keeps its edit: the
        // edit moved the revision, so the next poll reads it again anyway.
        self.upward.reports = scan.reports;
        // Keep the pre-read key: a concurrent delivery or our own writes
        // during this scan must make the following poll refresh again.
        self.upward.last_poll = Some((scan.key, Instant::now(), scan.retry));
    }

    /// Wait for the scan in flight, for callers that need its answer now.
    #[cfg(test)]
    pub(super) fn await_upward_scan(&mut self) {
        if let Some(scanning) = self.upward.scanning.take() {
            if let Ok(scan) = scanning.recv() {
                let (send, receive) = channel();
                let _ = send.send(scan);
                self.upward.scanning = Some(receive);
                self.land_upward_scan();
            }
        }
    }

    fn edit_upward(&mut self, id: &str, edit: impl FnOnce(&mut Value)) -> Result<(), String> {
        let root = self.root();
        let _lock = mail::lock_review(&root, id)?;
        let mut state = mail::review(&root, id);
        edit(&mut state);
        mail::save_review(&root, id, &state)?;
        if let Some((_, saved)) = self
            .upward
            .reports
            .iter_mut()
            .find(|(message, _)| message.id == id)
        {
            *saved = state;
        }
        Ok(())
    }

    fn queue_upward(&mut self, id: &str, direction: &str) -> Result<(), String> {
        if mail::review(&self.root(), id)["status"] == "running" {
            return Err("Abraxas is already handling this report.".into());
        }
        self.edit_upward(id, |state| {
            state["status"] = json!("queued");
            state["direction"] = json!(direction);
            state["automatic"] = json!(false);
            state["error"] = Value::Null;
        })
    }

    /// User turns and their receipts come first. Reports never interrupt,
    /// clear Stop, or replace a proposal still awaiting a decision.
    pub(super) fn take_upward(&mut self) -> Option<String> {
        if !self.voice
            || self.abraxas_active()
            || self.oracle_paused
            || abraxas::followups_paused(&self.oracle_session_dir)
            || self.applying.is_some()
            || self.pending.is_some()
            || !self.queued.is_empty()
            || !self.oracle_unread.is_empty()
            || abraxas::schedule::turn_holder(&self.oracle_session_dir).is_some()
            || abraxas::schedule::active(&self.oracle_session_dir).is_some()
        {
            return None;
        }
        let guard = abraxas::schedule::lock_now(&self.root().join("upward/dispatch.lock")).ok()?;
        // This runs every idle frame. `collect_upward` keeps each report's
        // review state and re-reads it whenever the review revision moves, so
        // only reports it last saw queued are worth a read here — under the
        // lock, to confirm. Reading every review file each frame (thousands
        // of them) was most of the window's frame time.
        let queued: Vec<Message> = self
            .upward
            .reports
            .iter()
            .filter(|(_, state)| state["status"] == "queued")
            .map(|(message, _)| message.clone())
            .collect();
        for message in queued {
            let state = mail::review(&self.root(), &message.id);
            if state["status"] != "queued" {
                continue;
            }
            if state["automatic"] == true && !mail::auto_review(&self.root()) {
                continue;
            }
            let context = self.report_context(&message);
            match context {
                Ok((multiverse, universe)) => {
                    self.enter(&multiverse);
                    self.focus = universe;
                    self.upward.active = Some(message.id.clone());
                    self.upward.dispatch = Some(guard);
                    self.remember_event(
                        false,
                        format!(
                            "Abraxas is reviewing {}’s {}.",
                            message.from_name, message.kind
                        ),
                    );
                    let direction = state["direction"].as_str().unwrap_or_default();
                    if !direction.trim().is_empty() {
                        self.remember_event(
                            true,
                            format!(
                                "Direction for {} (report {}):\n\n{direction}",
                                message.from_name, message.id
                            ),
                        );
                    }
                    let mut request = message.review_request(direction);
                    request.push_str(if mail::auto_reply(&self.root()) {
                        "\nHOST GRANT: Guidance charges to existing beings of the reporting God, and raise for failed/interrupted beings, can apply automatically. Inspect current state first. Paused/stopped/held branches and permission requests are excluded. Other rites use Apply/Auto-accept."
                    } else {
                        "\nHOST GRANT: Automatic replies/recovery are off. All rites use Apply/Auto-accept."
                    });
                    return Some(request);
                }
                Err(error) => {
                    let _ = self.edit_upward(&message.id, |state| {
                        state["status"] = json!("failed");
                        state["error"] = json!(error);
                    });
                }
            }
        }
        None
    }

    fn report_context(
        &self,
        message: &Message,
    ) -> Result<(kaos_universe::Multiverse, String), String> {
        report_context(&self.root(), &self.store, message)
    }

    pub(super) fn mark_upward_running(&mut self, result: &Path) -> Result<(), String> {
        let Some(id) = self.upward.active.clone() else {
            return Ok(());
        };
        self.edit_upward(&id, |state| {
            state["status"] = json!("running");
            state["result"] = json!(result);
        })
    }

    pub(super) fn defer_upward(&mut self) -> bool {
        if self.upward.active.take().is_none() {
            return false;
        }
        self.upward.dispatch = None;
        true // still durably queued; a scheduled turn won the race
    }

    pub(super) fn finish_upward_vision(&mut self, vision: &abraxas::Vision) {
        if self.upward.active.is_some() {
            self.finish_upward(json!({"speech":vision.speech,"source":vision.source,
                "casting":vision.casting.as_ref().map(Casting::saved),"retries":vision.retries}));
        }
    }

    pub(super) fn finish_upward(&mut self, result: Value) {
        let Some(id) = self.upward.active.take() else {
            return;
        };
        if let Err(error) = self.edit_upward(&id, |state| record_result(state, result)) {
            self.notice = Some(error);
        }
        self.upward.dispatch = None;
    }

    /// The user's standing grant covers replies and recovery in the reporting
    /// God's branch. Broader changes keep the ordinary acceptance setting.
    pub(super) fn upward_auto_response(&self, casting: &Casting) -> bool {
        if !mail::auto_reply(&self.root())
            || casting.rites.is_empty()
            || self.oracle_paused
            || abraxas::followups_paused(&self.oracle_session_dir)
        {
            return false;
        }
        let Some((message, _)) = self
            .upward
            .reports
            .iter()
            .find(|(message, _)| self.upward.active.as_deref() == Some(&message.id))
        else {
            return false;
        };
        let Ok((multiverse, _)) = self.report_context(message) else {
            return false;
        };
        if self
            .catalog()
            .is_ok_and(|catalog| catalog.is_paused(&multiverse))
        {
            return false;
        }
        let Ok(registry) = multiverse.registry() else {
            return false;
        };
        let world = World::read_in(&self.store, &registry);
        let Some(god) = world.gods.iter().find(|god| god.id == message.from_god) else {
            return false;
        };
        casting.rites.iter().all(|rite| match rite {
            Rite::Charge {
                god: target, being, ..
            } => {
                target == &message.from_god
                    && god
                        .being(being)
                        .is_some_and(|agent| branch_available(god, agent))
            }
            Rite::Resume { god: target, being } => {
                target == &message.from_god
                    && god.being(being).is_some_and(|agent| {
                        branch_available(god, agent)
                            && matches!(agent.status.as_str(), "failed" | "interrupted")
                    })
            }
            _ => false,
        })
    }

    pub(super) fn upward_response_held(&self, casting: &Casting) -> bool {
        let Some((message, _)) = self.upward.reports.iter().find(|(message, state)| {
            self.upward.active.as_deref() == Some(&message.id)
                || (state["proposal"] == "pending"
                    && state["answer"]["casting"]["source"] == casting.source)
        }) else {
            return false;
        };
        self.oracle_paused
            || response_held(
                &self.root(),
                &self.store,
                &self.oracle_session_dir,
                message,
                casting,
            )
    }

    /// Held proposals are revisited on a worker, never by scanning every God
    /// on every UI frame. Unknown or stale answers keep approval held.
    pub(super) fn upward_response_held_async(&mut self, casting: &Casting) -> bool {
        let Some((message, _)) = self.upward.reports.iter().find(|(message, state)| {
            self.upward.active.as_deref() == Some(&message.id)
                || (state["proposal"] == "pending"
                    && state["answer"]["casting"]["source"] == casting.source)
        }) else {
            return false;
        };
        let message = message.clone();
        if self.oracle_paused || abraxas::followups_paused(&self.oracle_session_dir) {
            return true;
        }
        let key = (casting.source.clone(), message.id.clone());
        if let Some((key, receiver)) = &self.upward.hold_reading {
            match receiver.try_recv() {
                Ok(held) => {
                    self.upward.hold_checked = Some((key.clone(), Instant::now(), held));
                    self.upward.hold_reading = None;
                }
                Err(TryRecvError::Disconnected) => self.upward.hold_reading = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((checked, at, held)) = &self.upward.hold_checked {
            if checked == &key && at.elapsed() < RESYNC {
                let held = *held;
                // A permission to apply is consumed once, never reused for a
                // new proposal that happens to have identical Rebis source.
                if !held {
                    self.upward.hold_checked = None;
                }
                return held;
            }
        }
        if self.upward.hold_reading.is_none() {
            let (sender, receiver) = channel();
            self.upward.hold_reading = Some((key, receiver));
            let (root, store, session_dir, casting, wake) = (
                self.root(),
                self.store.clone(),
                self.oracle_session_dir.clone(),
                casting.clone(),
                self.wake.clone(),
            );
            std::thread::spawn(move || {
                let held = response_held(&root, &store, &session_dir, &message, &casting);
                let _ = sender.send(held);
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            });
        }
        true
    }

    /// A report's proposal belongs to its original multiverse even if the
    /// person navigates elsewhere before pressing Apply.
    pub(super) fn upward_proposal_context(&mut self, source: &str) -> Result<(), String> {
        let message = self
            .upward
            .reports
            .iter()
            .find(|(_, state)| {
                state["proposal"] == "pending" && state["answer"]["casting"]["source"] == source
            })
            .map(|(message, _)| message.clone());
        if let Some(message) = message {
            let (multiverse, universe) = self.report_context(&message)?;
            self.enter_for_proposal(&multiverse);
            self.focus = universe;
        }
        Ok(())
    }

    pub(super) fn upward_proposal_accepted(&mut self, source: &str) {
        let ids: Vec<_> = self
            .upward
            .reports
            .iter()
            .filter(|(_, state)| {
                state["proposal"] == "pending" && state["answer"]["casting"]["source"] == source
            })
            .map(|(message, _)| message.id.clone())
            .collect();
        for id in ids {
            if let Err(error) = self.edit_upward(&id, |state| state["proposal"] = json!("accepted"))
            {
                self.notice = Some(error);
            }
        }
    }

    pub(super) fn upward_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let waiting = self
            .upward
            .reports
            .iter()
            .filter(|(_, state)| {
                matches!(
                    state["status"].as_str(),
                    Some("waiting" | "queued" | "running" | "failed" | "interrupted")
                ) || (state["proposal"] == "pending" && state["status"] != "dismissed")
            })
            .count();
        egui::CollapsingHeader::new(format!("God reports · {waiting} need attention"))
            .id_salt("upward-inbox-header").show(ui, |ui| {
            let mut automatic = self.upward.automatic;
            if ui.checkbox(&mut automatic, "Let Abraxas handle reports automatically")
                .on_hover_text("Review reports under your existing instructions, without interrupting your messages or resuming Stop.").changed() {
                match mail::set_auto_review(&self.root(), automatic) {
                    Ok(()) => self.upward.automatic = automatic,
                    Err(error) => self.notice = Some(error),
                }
            }
            let mut auto_reply = self.upward.auto_reply;
            if ui.checkbox(&mut auto_reply, "Allow automatic replies and recovery")
                .on_hover_text("Send guidance and retry failed beings in the reporting God's branch. Explicit pauses, stops, permission requests, and broader changes keep their existing controls.").changed() {
                match mail::set_auto_reply(&self.root(), auto_reply) {
                    Ok(()) => self.upward.auto_reply = auto_reply,
                    Err(error) => self.notice = Some(error),
                }
            }
            if self.oracle_paused || abraxas::followups_paused(&self.oracle_session_dir) {
                ui.label("Handling is paused. Send Abraxas a message to resume.");
            }
            if self.upward.reports.is_empty() { ui.label("No God reports yet."); }
            egui::ScrollArea::vertical().id_salt("upward-reports").max_height(280.0).min_scrolled_height(0.0).show(ui, |ui| {
                // The newest few hundred. Every report ever delivered stays
                // in the store; laying all of them out each frame (3,105, and
                // a clone of each) was a stall of its own once opened.
                let total = self.upward.reports.len();
                let newest = self.upward.reports[total.saturating_sub(REPORTS_SHOWN)..].to_vec();
                if total > REPORTS_SHOWN {
                    ui.colored_label(ink.faint, format!("Newest {REPORTS_SHOWN} of {total} reports."));
                }
                for (message, state) in newest.into_iter().rev() {
                    ui.push_id(&message.id, |ui| {
                        egui::CollapsingHeader::new(format!("{} · {} · {}", message.from_name, message.kind,
                            state["status"].as_str().unwrap_or("waiting")))
                            .id_salt("upward-report-header").show(ui, |ui| {
                            ui.label(format!("{} / {} / {}", message.multiverse, message.universe, message.from_god));
                            ui.small(crate::timestamp::millis(message.at));
                            ui.add(egui::Label::new(&message.text).wrap());
                            if let Some(error) = state["error"].as_str() { ui.colored_label(ink.danger, error); }
                            if let Some(answer) = state["answer"]["speech"].as_str() {
                                ui.separator(); ui.strong("Abraxas response");
                                ui.small(crate::timestamp::millis(state["answered_at"].as_u64().unwrap_or(0)));
                                ui.add(egui::Label::new(answer).wrap());
                            }
                            if state["proposal"] == "pending" {
                                ui.label("Proposed reply or follow-up: awaiting acceptance.");
                                if ui.add_enabled(self.voice && !self.abraxas_active() && self.pending.is_none() && self.applying.is_none(),
                                    egui::Button::new("Review proposed rites")).clicked() {
                                    if let Ok(vision) = abraxas::worker::decode(&state["answer"]) {
                                        if let Some(casting) = vision.casting {
                                            match self.upward_proposal_context(&casting.source) {
                                                Ok(()) => { self.pending = Some(casting); self.consent_asking = !self.auto_accept; }
                                                Err(error) => self.notice = Some(error),
                                            }
                                        }
                                    }
                                }
                            } else if state["proposal"] == "accepted" {
                                ui.small("Rites accepted; delivery and work completion are shown by their receipts.");
                            }
                            if state["status"] != "running" {
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button("Reply in main input").clicked() {
                                        self.upward.reply_to = Some(message.id.clone());
                                    }
                                    if ui.button(if matches!(state["status"].as_str(), Some("failed" | "interrupted")) { "Retry review" } else { "Ask Abraxas to handle" }).clicked() {
                                        if let Err(error) = self.queue_upward(&message.id, "") { self.notice = Some(error); }
                                    }
                                    if state["status"] != "dismissed" && ui.small_button("Dismiss report").clicked() {
                                        if let Err(error) = self.edit_upward(&message.id, |state| state["status"] = json!("dismissed")) {
                                            self.notice = Some(error);
                                        }
                                    }
                                });
                            }
                        });
                    });
                }
            });
        });
    }

    pub(super) fn upward_reply_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Some(id) = self.upward.reply_to.as_ref() else {
            return;
        };
        let name = self
            .upward
            .reports
            .iter()
            .find(|(m, _)| &m.id == id)
            .map_or(id.as_str(), |(m, _)| m.from_name.as_str());
        let label = format!("Replying to {name} · report {id}");
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(ink.accent, label);
            if ui.small_button("Cancel reply").clicked() {
                self.upward.reply_to = None;
            }
        });
    }

    /// A report reply uses the ordinary composer and the durable review queue.
    /// The speaking Abraxas picks it up after its current turn; mirrors need
    /// no second composer or separate chat session.
    pub(super) fn submit_upward_reply(&mut self, text: &str) -> bool {
        let Some(id) = self.upward.reply_to.clone() else {
            return false;
        };
        let result = (|| {
            let name = self
                .upward
                .reports
                .iter()
                .find(|(m, _)| m.id == id)
                .map(|(m, _)| m.from_name.clone())
                .ok_or("That report is no longer available")?;
            if text.trim().is_empty() {
                return Err("Write a reply first".into());
            }
            self.queue_upward(&id, text)?;
            match abraxas::pause_followups(&self.oracle_session_dir, false) {
                Ok(()) => self.oracle_paused = false,
                Err(error) => {
                    self.notice = Some(format!(
                        "Reply queued, but handling could not resume: {error}"
                    ))
                }
            }
            let said = format!("Reply to {name} (report {id}):\n\n{text}");
            if self.voice {
                self.remember_line(true, said);
            } else {
                self.requests.push(Request::ReportDirection(said));
            }
            self.upward.reply_to = None;
            self.view_dirty = true;
            Ok::<_, String>(())
        })();
        if let Err(error) = result {
            self.notice = Some(error);
            self.draft = text.to_string();
        }
        true
    }

    pub(super) fn upward_state(&self) -> Value {
        json!({"automatic":mail::auto_review(&self.root()), "automatic_recovery":mail::auto_reply(&self.root()),
            "reports":self.upward.reports.iter().rev().take(64).map(|(message, state)| json!({
                "id":message.id,"god":message.from_god,"multiverse":message.multiverse,"universe":message.universe,
                "kind":message.kind,"status":state["status"],"proposal":state["proposal"],"error":state["error"]
            })).collect::<Vec<_>>()})
    }
}

fn report_context(
    root: &Path,
    store: &Path,
    message: &Message,
) -> Result<(kaos_universe::Multiverse, String), String> {
    let catalog = kaos_universe::Catalog::open_in(root)?;
    let multiverse = catalog.resolve(&message.multiverse)?;
    if catalog.home_of(&message.from_god).id != multiverse.id {
        return Err(
            "The reporting God has moved to another multiverse. Locate it before replying.".into(),
        );
    }
    if !multiverse.root.join("registry.json").is_file() {
        return Err("The reporting multiverse is no longer available.".into());
    }
    let registry = multiverse.registry()?;
    let universe = registry.resolve(&message.universe)?;
    let world = World::read_in(store, &registry);
    if !world
        .gods
        .iter()
        .any(|god| god.id == message.from_god && god.universe == universe.id)
    {
        return Err("The reporting God is no longer in its original multiverse and universe. Locate it before replying.".into());
    }
    Ok((multiverse, universe.id))
}

fn response_held(
    root: &Path,
    store: &Path,
    session_dir: &Path,
    message: &Message,
    casting: &Casting,
) -> bool {
    if abraxas::followups_paused(session_dir) {
        return true;
    }
    let Ok((multiverse, _)) = report_context(root, store, message) else {
        return true;
    };
    if kaos_universe::Catalog::open_in(root).is_ok_and(|catalog| catalog.is_paused(&multiverse)) {
        return true;
    }
    let Ok(registry) = multiverse.registry() else {
        return true;
    };
    let world = World::read_in(store, &registry);
    casting.rites.iter().any(|rite| match rite {
        Rite::Charge { god, being, .. } | Rite::Resume { god, being } => world
            .gods
            .iter()
            .find(|found| &found.id == god)
            .is_none_or(|god| {
                god.being(being)
                    .is_none_or(|agent| !branch_available(god, agent))
            }),
        _ => false,
    })
}

fn branch_available(
    god: &kaos_universe::cosmos::God,
    agent: &kaos_universe::cosmos::Being,
) -> bool {
    let workspace = std::fs::read_to_string(god.root.join("workspace.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    if workspace
        .as_ref()
        .is_none_or(|state| state["dispatch_enabled"] == false)
    {
        return false;
    }
    let mut next = Some(agent.id);
    for _ in 0..=god.beings.len() {
        let Some(id) = next else {
            return true;
        };
        let Some(member) = god.beings.iter().find(|member| member.id == id) else {
            return false;
        };
        if member.held
            || member.paused
            || matches!(
                member.status.as_str(),
                "paused" | "stopped" | "cancelled" | "permission" | "awaiting confirmation"
            )
        {
            return false;
        }
        next = member.manager;
    }
    false // An invalid parent cycle cannot authorize recovery.
}

fn record_result(state: &mut Value, result: Value) {
    state["answered_at"] = json!(kaos_universe::stamp());
    if let Some(error) = result["error"].as_str() {
        state["status"] = json!("failed");
        state["error"] = json!(error);
    } else {
        state["status"] = json!("reviewed");
        state["error"] = Value::Null;
    }
    state["proposal"] = if result["casting"]["rites"]
        .as_array()
        .is_some_and(|rites| !rites.is_empty())
    {
        json!("pending")
    } else {
        Value::Null
    };
    state["answer"] = result;
}

/// Reports keep a stable provenance marker even when their prose changes.
fn report_id(text: &str) -> Option<&str> {
    text.rsplit_once("Message `")?
        .1
        .split_once("`.")
        .map(|(id, _)| id)
}

pub(super) fn legacy_report(text: &str) -> bool {
    (text.starts_with("UPWARD MESSAGE · ") && report_id(text).is_some())
        || text.starts_with("Scheduled: ")
}

fn report_text(message: &Message) -> String {
    let heading = match message.kind.as_str() {
        "question" => "NEEDS YOUR OPINION",
        "request" => "NEEDS YOU",
        "blocked" => "BLOCKED",
        _ => "UPDATE",
    };
    format!("UPWARD MESSAGE · {heading}\n\n**{}** (`{}` · {} / {}) reports:\n\n{}\n\n_Use God reports to ask Abraxas to handle this or carry your direction back. Message `{}`._",
        if message.from_name.is_empty() { &message.from_god } else { &message.from_name },
        message.from_god, message.multiverse, message.universe, message.text, message.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_approval_does_not_wait_for_a_slow_guard_or_use_another_proposals_answer() {
        let mut f = Fixture::new("async-hold-check");
        f.studio.take_upward().unwrap();
        let casting = f.casting(vec![Rite::Charge {
            god: "a1b2".into(),
            being: "1".into(),
            message: "Continue".into(),
        }]);
        let (sender, receiver) = channel();
        f.studio.upward.hold_reading = Some(((casting.source.clone(), f.id.clone()), receiver));
        for _ in 0..50 {
            assert!(f.studio.upward_response_held_async(&casting));
        }
        assert!(
            f.studio.upward.hold_checked.is_none(),
            "no response means no approval"
        );
        sender.send(false).unwrap();
        let mut replacement = casting.clone();
        replacement.source.push_str(" ; replacement proposal");
        assert!(
            f.studio.upward_response_held_async(&replacement),
            "a late approval belongs only to its original proposal"
        );
        f.studio.oracle_paused = true;
        assert!(
            f.studio.upward_response_held_async(&replacement),
            "Stop still wins while a guard finishes"
        );
        f.studio
            .upward
            .hold_reading
            .take()
            .unwrap()
            .1
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
    }

    #[test]
    fn report_replies_use_the_main_composer_and_keep_failed_submissions() {
        let mut f = Fixture::new("shared-composer");
        f.studio.upward.reply_to = Some(f.id.clone());
        assert!(f
            .studio
            .submit_upward_reply("Check the error and retry the authorized task"));
        assert!(f.studio.upward.reply_to.is_none());
        assert_eq!(
            f.state()["direction"],
            "Check the error and retry the authorized task"
        );
        assert_eq!(f.state()["status"], "queued");
        assert!(
            f.studio.oracle.is_none(),
            "a reply waits for the report dispatcher"
        );
        assert!(
            !f.studio.conversation.last().unwrap().from_universe,
            "the person's reply is in the main chat"
        );
        assert!(f
            .studio
            .conversation
            .iter()
            .any(|line| line.from_universe && line.text.contains("UPWARD MESSAGE")));
        let restored = read_conversation(&f.studio.root());
        assert!(restored
            .iter()
            .any(|line| line.from_universe && line.text.contains("UPWARD MESSAGE")));
        f.studio
            .edit_upward(&f.id, |state| state["status"] = json!("running"))
            .unwrap();
        f.studio.upward.reply_to = Some(f.id.clone());
        f.studio
            .queue_message("Unrelated message from another view".into());
        assert_eq!(
            f.studio.queued.pop_front().unwrap().message,
            "Unrelated message from another view"
        );
        assert!(f.studio.submit_upward_reply("Keep this reply if busy"));
        assert_eq!(f.studio.draft, "Keep this reply if busy");
        assert_eq!(f.studio.upward.reply_to.as_deref(), Some(f.id.as_str()));
        assert!(
            f.studio.queued.is_empty(),
            "a directed reply is not an unrelated user turn"
        );
    }

    #[test]
    fn selecting_a_report_reuses_the_visible_main_input() {
        let mut f = Fixture::new("reply-clicks");
        let ctx = crate::test_context();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let draft = "Inspect the error and retry once";
        f.studio.draft = draft.into();
        let render = |f: &mut Fixture, events: Vec<egui::Event>| {
            let mut output = None;
            for pass in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        events: if pass == 0 { events.clone() } else { vec![] },
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1200.0, 1000.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| f.studio.abraxas_chat(ui, Ink::load(), 650.0));
                    },
                ));
            }
            output.unwrap()
        };
        let click = |output: &egui::FullOutput, prefix: &str| -> Vec<egui::Event> {
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text)
                        if text.galley.text() == prefix
                            || (prefix != "Ask" && text.galley.text().starts_with(prefix)) =>
                    {
                        let rect = text.galley.rect.translate(text.pos.to_vec2());
                        shape.clip_rect.contains_rect(rect).then_some(rect.center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing clickable {prefix}"));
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
        let mut output = render(&mut f, Vec::<egui::Event>::new());
        for label in ["God reports", "Reporter ·", "Reply in main input"] {
            output = render(&mut f, click(&output, label));
        }
        assert_eq!(
            f.studio.draft, draft,
            "choosing a report keeps the current draft"
        );
        assert_eq!(f.studio.upward.reply_to.as_deref(), Some(f.id.as_str()));
        output = render(&mut f, click(&output, "Cancel reply"));
        assert!(f.studio.upward.reply_to.is_none());
        assert_eq!(f.studio.draft, draft);
        output = render(&mut f, click(&output, "Reply in main input"));
        render(&mut f, click(&output, "Ask"));
        assert!(f.studio.upward.reply_to.is_none());
        assert!(f.studio.draft.is_empty());
        assert_eq!(f.state()["direction"], draft);
        assert_eq!(f.state()["status"], "queued");
        assert!(f.studio.queued.is_empty());
    }

    #[test]
    fn old_reports_are_separated_without_reclassifying_user_quotes() {
        let f = Fixture::new("legacy-feed");
        let report = report_text(&f.studio.upward.reports[0].0);
        let lines = [
            json!({"text":report,"user":false}),
            json!({"text":report,"user":true}),
            json!({"text":report,"user":false,"channel":"chat"}),
        ];
        std::fs::write(
            f.studio.root().join("abraxas.jsonl"),
            lines
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let restored = read_conversation(&f.studio.root());
        assert_eq!(
            restored
                .iter()
                .map(|line| line.from_universe)
                .collect::<Vec<_>>(),
            [true, false, false]
        );
    }

    #[test]
    fn quiet_upward_polls_still_observe_external_reviews_and_new_messages() {
        let mut f = Fixture::new("poll-cache");
        f.refresh();
        f.refresh();
        assert!(f.studio.upward.last_poll.is_some());
        let prior = f.studio.upward.last_poll.as_ref().unwrap().1;
        f.refresh();
        assert_eq!(f.studio.upward.last_poll.as_ref().unwrap().1, prior);

        let mut state = f.state();
        state["status"] = json!("dismissed");
        mail::save_review(&f.studio.root(), &f.id, &state).unwrap();
        f.refresh();
        assert_eq!(f.studio.upward.reports[0].1["status"], "dismissed");
        let id = mail::post(
            &f.studio.root(),
            "a1b2",
            "Reporter",
            &f.studio.open.id,
            "origin",
            "question",
            "Which result should I publish?",
        )
        .unwrap();
        f.refresh();
        assert!(f
            .studio
            .upward
            .reports
            .iter()
            .any(|(message, _)| message.id == id));

        f.refresh();
        f.refresh();
        // An older writer may replace a review without advancing the token.
        // Even an unchanged poll key must eventually force a complete read.
        let mut state = f.state();
        state["status"] = json!("reviewed");
        std::fs::write(
            f.studio
                .root()
                .join("upward/reviews")
                .join(format!("{}.json", f.id)),
            state.to_string(),
        )
        .unwrap();
        f.studio.upward.last_poll.as_mut().unwrap().1 = Instant::now() - Duration::from_secs(61);
        f.refresh();
        assert_eq!(
            f.studio
                .upward
                .reports
                .iter()
                .find(|(message, _)| message.id == f.id)
                .unwrap()
                .1["status"],
            "reviewed"
        );
    }

    #[test]
    #[ignore = "prints release timings for durable report polling"]
    fn performance_audit_upward_poll() {
        for count in [0, 100, 500, 3000] {
            let store = super::super::tests::scratch(&format!("perf-upward-{count}"));
            let mut studio = Studio::open_in(store.clone());
            studio.oracle_session_dir = store.join("sessions");
            studio.hold_followups = true;
            for _ in 0..count {
                let id = mail::post(
                    &studio.root(),
                    "a1b2",
                    "Reporter",
                    &studio.open.id,
                    "origin",
                    "update",
                    "The task has completed; evidence is in its output.",
                )
                .unwrap();
                mail::save_review(
                    &studio.root(),
                    &id,
                    &json!({"status":"reviewed","retained":true}),
                )
                .unwrap();
            }
            while !mail::drain(&studio.root()).is_empty() {}
            // What the window's thread pays (the call) against what the
            // scan costs behind it (until it lands).
            let cold = Instant::now();
            studio.collect_upward();
            let cold_frame_ms = cold.elapsed().as_secs_f64() * 1000.0;
            studio.await_upward_scan();
            let cold_ms = cold.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(studio.upward.reports.len(), count);
            let mut times = Vec::new();
            let mut frames = Vec::new();
            for _ in 0..30 {
                studio.upward_checked = Instant::now() - Duration::from_secs(1);
                studio.upward.last_poll = None;
                let start = Instant::now();
                studio.collect_upward();
                frames.push(start.elapsed().as_secs_f64() * 1000.0);
                studio.await_upward_scan();
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(f64::total_cmp);
            frames.sort_by(f64::total_cmp);
            println!(
                "PERF {}",
                json!({"case":"upward_poll","reports":count,"cold_ms":cold_ms,
                "cold_frame_ms":cold_frame_ms,"scan_p50_ms":times[15],"scan_max_ms":times[29],
                "frame_p50_ms":frames[15],"frame_max_ms":frames[29]})
            );
            drop(studio);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    struct Fixture {
        store: PathBuf,
        studio: Studio,
        id: String,
    }
    impl Fixture {
        fn new(name: &str) -> Self {
            let store = std::env::temp_dir().join(format!(
                "kaos-upward-review-{name}-{}-{}",
                std::process::id(),
                kaos_universe::stamp()
            ));
            std::fs::create_dir_all(&store).unwrap();
            let mut studio = Studio::open_in(store.clone());
            studio.oracle_session_dir = store.join("sessions");
            studio.hold_followups = true;
            studio.background_cast = true;
            kaos_universe::atomic_write(
                &store.join("a1b2/meta.json"),
                &json!({"name":"Reporter"}).to_string(),
            )
            .unwrap();
            kaos_universe::atomic_write(&store.join("a1b2/workspace.json"), &json!({"version":1,"cwd":"/tmp","auto":true,"dispatch_enabled":true,"agents":[
                {"id":0,"name":"Reporter","role":"manager","manager":null,"status":"idle","queue":[]},
                {"id":1,"name":"Worker","role":"worker","manager":0,"status":"failed","queue":[]}
            ]}).to_string()).unwrap();
            studio.await_reading(true);
            let id = mail::post(
                &studio.root(),
                "a1b2",
                "Reporter",
                &studio.open.id,
                "origin",
                "blocked",
                "Worker failed: retry the authorized task after inspecting the error.",
            )
            .unwrap();
            studio.collect_upward();
            studio.await_upward_scan();
            assert!(
                studio.report_context(&studio.upward.reports[0].0).is_ok(),
                "{:?}",
                studio.report_context(&studio.upward.reports[0].0)
            );
            Self { store, studio, id }
        }
        fn refresh(&mut self) {
            self.studio.upward_checked = Instant::now() - Duration::from_secs(1);
            self.studio.collect_upward();
            self.studio.await_upward_scan();
        }
        fn state(&self) -> Value {
            mail::review(&self.studio.root(), &self.id)
        }
        fn casting(&self, rites: Vec<Rite>) -> Casting {
            Casting {
                source: "(raise \"a1b2/1\")".into(),
                universe: "origin".into(),
                god: "a1b2".into(),
                by: "abraxas".into(),
                at: kaos_universe::stamp(),
                rites,
                steps: vec![],
            }
        }
        fn change(&self, edit: impl FnOnce(&mut Value)) {
            let path = self.store.join("a1b2/workspace.json");
            let mut value: Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            edit(&mut value);
            kaos_universe::atomic_write(&path, &value.to_string()).unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            self.studio.await_reading(true);
            let _ = std::fs::remove_dir_all(&self.store);
        }
    }

    #[test]
    fn upward_backlog_retention_recovers_after_save_failure_without_duplicates() {
        let mut f = Fixture::new("batch-retention");
        let root = f.studio.root();
        // Simulate a crash after the conversation was saved but before its
        // delivery flag was committed. The existing report must not repeat.
        let mut original = f.state();
        original["retained"] = json!(false);
        mail::save_review(&root, &f.id, &original).unwrap();
        let before = abraxas::Chat::open_in(&f.studio.oracle_session_dir, abraxas::CHAT_ID)
            .turns()
            .len();
        let ids: Vec<_> = (0..16)
            .map(|_| {
                mail::post(
                    &root,
                    "a1b2",
                    "Reporter",
                    &f.studio.open.id,
                    "origin",
                    "update",
                    "Another report in the startup backlog",
                )
                .unwrap()
            })
            .collect();
        f.refresh();
        let chat = abraxas::Chat::open_in(&f.studio.oracle_session_dir, abraxas::CHAT_ID);
        assert_eq!(chat.turns().len(), before + 2 * ids.len());
        assert_eq!(
            chat.turns()
                .iter()
                .filter(|turn| report_id(&turn.text) == Some(f.id.as_str()))
                .count(),
            1
        );
        assert!(ids
            .iter()
            .all(|id| mail::review(&root, id)["retained"] == true));
        f.refresh();
        assert_eq!(
            abraxas::Chat::open_in(&f.studio.oracle_session_dir, abraxas::CHAT_ID)
                .turns()
                .len(),
            chat.turns().len()
        );

        // A failed atomic save must leave every pending delivery retryable.
        let blocked = f.store.join("blocked-sessions");
        std::fs::create_dir_all(blocked.join("abraxas.session")).unwrap();
        f.studio.oracle_session_dir = blocked.clone();
        let id = mail::post(
            &root,
            "a1b2",
            "Reporter",
            &f.studio.open.id,
            "origin",
            "update",
            "Retain only after the save succeeds",
        )
        .unwrap();
        f.refresh();
        assert_ne!(mail::review(&root, &id)["retained"], true);
        std::fs::remove_dir(blocked.join("abraxas.session")).unwrap();
        f.refresh();
        assert_eq!(mail::review(&root, &id)["retained"], true);
        assert_eq!(
            abraxas::Chat::open_in(&blocked, abraxas::CHAT_ID)
                .turns()
                .iter()
                .filter(|turn| report_id(&turn.text) == Some(id.as_str()))
                .count(),
            1
        );
    }

    #[test]
    #[ignore = "measures initial report import with a large saved conversation"]
    fn upward_startup_backlog_profile() {
        let mut f = Fixture::new("startup-backlog");
        let mut session = kaos_core::sessions::Session::new("sim", "");
        session.id = abraxas::CHAT_ID.into();
        for _ in 0..750 {
            session.push(kaos_core::sessions::Role::User, "Existing task");
            session.push(
                kaos_core::sessions::Role::Model,
                "Saved evidence. ".repeat(250),
            );
        }
        kaos_core::sessions::Store::new(&f.studio.oracle_session_dir)
            .save(&session)
            .unwrap();
        for _ in 0..415 {
            mail::post(
                &f.studio.root(),
                "a1b2",
                "Reporter",
                &f.studio.open.id,
                "origin",
                "update",
                "Retained report evidence",
            )
            .unwrap();
        }
        while !mail::drain(&f.studio.root()).is_empty() {}
        let start = Instant::now();
        f.refresh();
        eprintln!(
            "startup: imported 415 reports into a 3 MB conversation in {:?}",
            start.elapsed()
        );
        let count = abraxas::Chat::open_in(&f.studio.oracle_session_dir, abraxas::CHAT_ID)
            .turns()
            .len();
        f.refresh();
        assert_eq!(
            abraxas::Chat::open_in(&f.studio.oracle_session_dir, abraxas::CHAT_ID)
                .turns()
                .len(),
            count
        );
    }

    #[test]
    fn upward_queue_obeys_user_priority_stop_busy_and_pending_proposals() {
        let mut f = Fixture::new("priority");
        assert_eq!(f.state()["status"], "queued");
        f.studio.oracle_paused = true;
        assert!(f.studio.take_upward().is_none());
        f.studio.oracle_paused = false;
        abraxas::pause_followups(&f.studio.oracle_session_dir, true).unwrap();
        assert!(f.studio.take_upward().is_none());
        abraxas::pause_followups(&f.studio.oracle_session_dir, false).unwrap();
        f.studio.queue_message("My instruction comes first".into());
        assert!(f.studio.take_upward().is_none());
        f.studio.queued.clear();
        let (_sender, receiver) = channel();
        f.studio.oracle = Some((receiver, Instant::now()));
        assert!(f.studio.take_upward().is_none());
        f.studio.oracle = None;
        f.studio.pending = Some(f.casting(vec![]));
        assert!(f.studio.take_upward().is_none());
        f.studio.pending = None;
        f.studio
            .queue_upward(&f.id, "Keep the existing budget and retry once")
            .unwrap();
        let request = f
            .studio
            .take_upward()
            .expect("a report becomes a real agent turn");
        assert!(request.starts_with("[KAOS UPWARD REVIEW]"));
        assert!(request.contains("a1b2/0"));
        assert!(request.contains("Keep the existing budget and retry once"));
        assert_eq!(f.studio.focus, "origin");
        assert_eq!(f.studio.upward.active.as_deref(), Some(f.id.as_str()));
    }

    #[test]
    fn upward_reports_arriving_during_a_turn_preserve_its_trace_and_session() {
        let mut f = Fixture::new("during-turn");
        let (_sender, receiver) = channel();
        f.studio.oracle = Some((receiver, Instant::now()));
        f.studio.acts.push(converse::Act::of(
            &json!({"kind":"read","tool":"read evidence"}),
        ));
        f.studio
            .oracle_updates
            .push("Still reviewing evidence".into());
        let second = mail::post(
            &f.studio.root(),
            "a1b2",
            "Reporter",
            &f.studio.open.id,
            "origin",
            "question",
            "Which branch?",
        )
        .unwrap();
        f.refresh();
        assert_eq!(f.studio.acts.len(), 1);
        assert_eq!(f.studio.oracle_updates.len(), 1);
        assert_eq!(f.studio.conversation.last().unwrap().acts.len(), 0);
        let chat = abraxas::Chat::open_in(&f.studio.oracle_session_dir, abraxas::CHAT_ID);
        assert!(!chat.turns().iter().any(|turn| turn.text.contains(&second)));
        f.studio.oracle = None;
        f.refresh();
        f.refresh();
        let chat = abraxas::Chat::open_in(&f.studio.oracle_session_dir, abraxas::CHAT_ID);
        assert_eq!(
            chat.turns()
                .iter()
                .filter(|turn| turn.text.contains(&second))
                .count(),
            1
        );
        assert_eq!(
            f.studio
                .conversation
                .iter()
                .filter(|line| line.text.contains(&second))
                .count(),
            1
        );
    }

    #[test]
    fn upward_recovery_auto_accepts_only_existing_unheld_beings_in_reporting_branch() {
        let mut f = Fixture::new("recovery");
        f.studio.take_upward().unwrap();
        let retry = f.casting(vec![Rite::Resume {
            god: "a1b2".into(),
            being: "1".into(),
        }]);
        assert!(f.studio.upward_auto_response(&retry));
        let reply = f.casting(vec![Rite::Charge {
            god: "a1b2".into(),
            being: "0".into(),
            message: "Proceed within the existing budget".into(),
        }]);
        assert!(f.studio.upward_auto_response(&reply));
        for status in [
            "stopped",
            "paused",
            "permission",
            "awaiting confirmation",
            "running",
        ] {
            f.change(|value| {
                value["agents"][1]["status"] = json!(status);
                // A live turn, as a host records it; a dead one reads failed.
                value["agents"][1]["runtime_pid"] = json!(std::process::id());
            });
            assert!(
                !f.studio.upward_auto_response(&retry),
                "must not retry {status}"
            );
        }
        f.change(|value| {
            value["agents"][1]["status"] = json!("failed");
            value["agents"][0]["paused"] = json!(true);
        });
        assert!(!f.studio.upward_auto_response(&retry));
        f.change(|value| {
            value["agents"][0]["paused"] = json!(false);
            value["dispatch_enabled"] = json!(false);
        });
        assert!(!f.studio.upward_auto_response(&retry));
        f.change(|value| value["dispatch_enabled"] = json!(true));
        assert!(
            !f.studio.upward_auto_response(&f.casting(vec![Rite::Resume {
                god: "someone-else".into(),
                being: "0".into()
            }]))
        );
        assert!(!f
            .studio
            .upward_auto_response(&f.casting(vec![Rite::Unmake { god: "a1b2".into() }])));
        mail::set_auto_reply(&f.studio.root(), false).unwrap();
        assert!(!f.studio.upward_auto_response(&reply));
        mail::set_auto_reply(&f.studio.root(), true).unwrap();
        f.studio.land(abraxas::Vision {
            speech: "Retrying the failed worker under your task.".into(),
            source: Some(retry.source.clone()),
            casting: Some(retry),
            retries: vec![],
        });
        assert!(
            !f.studio.auto_accept,
            "general acceptance stays independent"
        );
        assert!(f.studio.pending.is_none());
        assert!(f
            .studio
            .requests
            .iter()
            .any(|request| matches!(request, Request::CastInBackground(..))));
        assert_eq!(f.state()["status"], "reviewed");
        assert_eq!(f.state()["proposal"], "accepted");
    }

    #[test]
    fn upward_failed_or_interrupted_review_is_durable_and_does_not_auto_repeat() {
        let mut f = Fixture::new("restart");
        f.studio.take_upward().unwrap();
        f.studio
            .mark_upward_running(&f.store.join("lost.result"))
            .unwrap();
        f.studio.upward.active = None;
        f.studio.upward.dispatch = None; // the old window exits
        f.refresh();
        assert_eq!(f.state()["status"], "interrupted");
        assert!(f.studio.take_upward().is_none());
        f.studio
            .queue_upward(&f.id, "Check before retrying")
            .unwrap();
        assert!(f.studio.take_upward().is_some());
        f.studio.finish_upward(json!({"error":"provider offline"}));
        f.refresh();
        assert_eq!(f.state()["status"], "failed");
        assert!(f.studio.take_upward().is_none());
    }

    /// An update is shown and kept but never starts an Abraxas turn on its
    /// own; the blocked report beside it still does.
    #[test]
    fn an_update_is_shown_without_an_automatic_review() {
        let mut f = Fixture::new("update-noted");
        let update = mail::post(
            &f.studio.root(),
            "a1b2",
            "Reporter",
            &f.studio.open.id,
            "origin",
            "update",
            "Nothing owed; the link is registered.",
        )
        .unwrap();
        f.refresh();
        assert!(f
            .studio
            .upward
            .reports
            .iter()
            .any(|(message, _)| message.id == update));
        assert_eq!(mail::review(&f.studio.root(), &update)["status"], "waiting");
        assert_eq!(f.state()["status"], "queued");
        let request = f.studio.take_upward().unwrap();
        assert!(request.contains(&f.id) && !request.contains(&update));
    }

    #[test]
    fn upward_reply_keeps_its_multiverse_when_the_person_navigates_elsewhere() {
        let mut f = Fixture::new("scope");
        let original = f.studio.open.clone();
        let mut catalog = f.studio.catalog().unwrap();
        let far = catalog.create("Far realm").unwrap();
        far.registry().unwrap().active().admit("a1b2").unwrap();
        catalog.claim("a1b2", &far).unwrap();
        f.id = mail::post(
            &f.studio.root(),
            "a1b2",
            "Reporter",
            &far.id,
            "origin",
            "question",
            "Which next step?",
        )
        .unwrap();
        f.refresh();
        let request = f.studio.take_upward().unwrap();
        assert!(request.contains(&far.id));
        assert_eq!(f.studio.open.id, far.id);
        assert!(
            !request.contains("(command \"Reporter/0"),
            "ids address repeated display names"
        );
        mail::set_auto_reply(&f.studio.root(), false).unwrap();
        f.studio.enter(&original);
        let casting = f.casting(vec![Rite::Charge {
            god: "a1b2".into(),
            being: "0".into(),
            message: "Follow the existing task".into(),
        }]);
        f.studio.land(abraxas::Vision {
            speech: "Proposed direction".into(),
            source: Some(casting.source.clone()),
            casting: Some(casting.clone()),
            retries: vec![],
        });
        assert!(f.studio.pending.is_some());
        f.studio.enter(&original);
        // A slow world reader must not hold the Apply click hostage. The
        // fallback disconnect bounds this test if the blocking path returns.
        let (send, receive) = channel();
        f.studio.readings = receive;
        f.studio.reading = true;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            drop(send);
        });
        let ctx = crate::test_context();
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 800.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| f.studio.consent_popup(ctx, Ink::load()),
            )
        };
        for _ in 0..3 {
            let _ = frame(vec![]);
        }
        let output = frame(vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::epaint::Shape::Text(text) = &shape.shape {
                    (text.galley.text() == "Apply").then(|| text.pos + text.galley.size() * 0.5)
                } else {
                    None
                }
            })
            .expect("the proposal offers Apply");
        for pressed in [true, false] {
            let output = frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            assert!(output
                .viewport_output
                .values()
                .all(|viewport| !viewport.commands.contains(&egui::ViewportCommand::Close)));
        }
        assert!(
            f.studio.reading,
            "Apply leaves the slow reading on its worker"
        );
        assert!(!f.studio.consent_asking);
        assert!(f.studio.pending.is_none());
        assert_eq!(
            f.studio
                .requests
                .iter()
                .filter(|request| matches!(request, Request::CastInBackground(..)))
                .count(),
            1
        );
        assert_eq!(f.studio.open.id, far.id, "Apply uses the reporting realm");
        assert_eq!(f.state()["proposal"], "accepted");
    }

    #[test]
    fn upward_recovery_cannot_override_a_stop_even_with_general_auto_accept() {
        let mut f = Fixture::new("stop-gate");
        f.studio.take_upward().unwrap();
        f.studio.auto_accept = true;
        f.change(|value| {
            value["agents"][1]["status"] = json!("stopped");
            value["agents"][1]["held"] = json!(true);
        });
        let casting = f.casting(vec![Rite::Resume {
            god: "a1b2".into(),
            being: "1".into(),
        }]);
        f.studio.land(abraxas::Vision {
            speech: "Proposed retry".into(),
            source: Some(casting.source.clone()),
            casting: Some(casting),
            retries: vec![],
        });
        assert!(f.studio.pending.is_some());
        f.studio.accept_waiting();
        assert!(f.studio.pending.is_some());
        assert!(
            !f.studio.consent_asking,
            "held recovery stays inline with Auto-accept on"
        );
        assert!(!f
            .studio
            .requests
            .iter()
            .any(|request| matches!(request, Request::CastInBackground(..))));
    }

    #[test]
    fn upward_completed_response_survives_a_closed_window_without_repeating_work() {
        let mut f = Fixture::new("saved-answer");
        f.studio.take_upward().unwrap();
        let result = f.store.join("review.result");
        f.studio.mark_upward_running(&result).unwrap();
        let casting = f.casting(vec![Rite::Resume {
            god: "a1b2".into(),
            being: "1".into(),
        }]);
        kaos_universe::atomic_write(&result, &json!({"speech":"The reply is ready", "source":casting.source,"casting":casting.saved(),"retries":[]}).to_string()).unwrap();
        f.studio.upward.active = None;
        f.studio.upward.dispatch = None;
        f.refresh();
        assert_eq!(f.state()["status"], "reviewed");
        assert_eq!(f.state()["proposal"], "pending");
        assert_eq!(f.state()["answer"]["speech"], "The reply is ready");
        assert!(f.studio.take_upward().is_none());
    }

    #[test]
    fn upward_inbox_shows_source_controls_and_unclipped_report_in_a_narrow_panel() {
        let mut f = Fixture::new("narrow-inbox");
        let ctx = crate::test_context();
        let mut atlas = super::super::shot::Atlas::default();
        for width in [280.0, 640.0] {
            let mut output = None;
            let mut click = None;
            for frame in 0..9 {
                let events = click
                    .take()
                    .map(|pos| {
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
                    })
                    .unwrap_or_default();
                output = Some(ctx.run(
                    egui::RawInput {
                        events,
                        time: Some(frame as f64 + width as f64),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 700.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                            f.studio.upward_ui(ui, Ink::load());
                        });
                    },
                ));
                atlas.absorb(output.as_ref().unwrap());
                if width == 280.0 && (frame == 0 || frame == 3) {
                    click = output.as_ref().unwrap().shapes.iter().find_map(|shape| {
                        if let egui::Shape::Text(text) = &shape.shape {
                            let prefix = if frame == 0 {
                                "God reports"
                            } else {
                                "Reporter ·"
                            };
                            text.galley
                                .text()
                                .starts_with(prefix)
                                .then(|| text.galley.rect.translate(text.pos.to_vec2()).center())
                        } else {
                            None
                        }
                    });
                    assert!(click.is_some(), "the report header can be opened");
                }
            }
            let output = output.unwrap();
            if let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") {
                let dir = PathBuf::from(dir);
                std::fs::create_dir_all(&dir).unwrap();
                super::super::shot::rasterise(&ctx, output.clone(), Ink::load(), &atlas)
                    .save_png(dir.join(format!("upward-inbox-{width}.png")))
                    .unwrap();
            }
            let mut report = false;
            let mut controls = false;
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    if text.galley.text().contains("Allow automatic replies") {
                        controls = true;
                    }
                    if text.galley.text().contains("Worker failed:") {
                        report = true;
                        assert!(!text.galley.elided);
                        for row in &text.galley.rows {
                            let bounds = row.rect.translate(text.pos.to_vec2());
                            assert!(
                                bounds.right() <= shape.clip_rect.right() + 1.0
                                    && bounds.left() >= shape.clip_rect.left() - 1.0,
                                "report clipped at {width}: {bounds:?}"
                            );
                        }
                    }
                }
            }
            assert!(
                report && controls,
                "report and automation controls are visible at {width}"
            );
        }
    }

    #[test]
    fn upward_manual_mode_and_dismissal_survive_refresh() {
        let mut f = Fixture::new("manual");
        mail::set_auto_review(&f.studio.root(), false).unwrap();
        assert!(
            f.studio.take_upward().is_none(),
            "turning automation off also holds automatically queued reports"
        );
        f.studio
            .edit_upward(&f.id, |state| state["status"] = json!("waiting"))
            .unwrap();
        f.refresh();
        assert!(f.studio.take_upward().is_none());
        f.studio
            .queue_upward(&f.id, "My explicit direction")
            .unwrap();
        f.refresh();
        assert!(f.studio.take_upward().is_some());
        f.studio.finish_upward(json!({"speech":"Waiting for the missing decision","source":null,"casting":null,"retries":[]}));
        f.studio
            .edit_upward(&f.id, |state| state["status"] = json!("dismissed"))
            .unwrap();
        mail::set_auto_review(&f.studio.root(), true).unwrap();
        f.refresh();
        assert!(f.studio.take_upward().is_none());
    }
}
