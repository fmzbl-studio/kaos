use crate::{
    abraxas,
    api::{self, Api},
    command::{self, Incoming},
    config::{self, Config},
    draw::Visual,
    markup::{self, Part},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const LOG_LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub running: bool,
    pub status: String,
    pub events: VecDeque<String>,
    pub jobs: Vec<JobInfo>,
    /// An Abraxas turn, a job or undelivered replies: not a moment to restart.
    #[serde(default)]
    pub working: bool,
}

/// The binary on disk, by path. After a rebuild replaces it, Linux names the
/// running image `… (deleted)`; the path is what a new build lives at, and
/// what every turn, job and restart must launch.
pub fn executable() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let text = exe.to_string_lossy();
    Ok(match text.strip_suffix(" (deleted)") {
        Some(path) => PathBuf::from(path),
        None => exe,
    })
}

#[derive(Clone, Serialize, Deserialize)]
pub struct JobInfo {
    pub id: String,
    pub chat: i64,
    pub command: String,
    pub status: String,
    pub log: PathBuf,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Chat {
    pub(crate) workspace: PathBuf,
    pub(crate) model: String,
    pub(crate) session: String,
    /// The Aeon this chat's Abraxas turns address; empty follows the active one.
    #[serde(default)]
    pub(crate) aeon: String,
    /// Mirror Abraxas's answers from other surfaces and scheduled runs here.
    #[serde(default)]
    pub(crate) follow: bool,
    /// Alert here when the inbox gains something that needs the person.
    #[serde(default = "on")]
    pub(crate) notify: bool,
    /// An inbox item the next plain message answers.
    #[serde(default)]
    pub(crate) replying: Option<String>,
    /// The imaginary plane this chat works in, if it stepped into one:
    /// turns, rites and commands act there, and nothing of it is kept.
    #[serde(default)]
    pub(crate) plane: Option<String>,
    /// The answers to the question Abraxas last asked here with buttons,
    /// each the message its button sends; `/pick N` sends one.
    #[serde(default)]
    pub(crate) choice: Vec<String>,
}

fn on() -> bool {
    true
}

impl Chat {
    pub(crate) fn new(config: &Config) -> Self {
        Self {
            workspace: config.workspace.clone(),
            model: config.model.clone(),
            session: session_id(),
            aeon: String::new(),
            follow: false,
            notify: true,
            replying: None,
            plane: None,
            choice: Vec::new(),
        }
    }
}

/// Rites Abraxas proposed and the person has not yet applied or discarded.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Plan {
    pub(crate) id: String,
    pub(crate) chat: i64,
    pub(crate) registry: PathBuf,
    pub(crate) casting: Value,
    pub(crate) describe: String,
    pub(crate) source: String,
    pub(crate) destructive: bool,
    /// A scheduled run's event file, acknowledged once the plan is settled.
    #[serde(default)]
    pub(crate) event: Option<PathBuf>,
}

/// What the watcher has already told the person, so restarts do not repeat it.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Seen {
    pub(crate) primed: bool,
    /// Inbox item id → the revision last announced.
    pub(crate) items: BTreeMap<String, u64>,
    pub(crate) events: Vec<String>,
    /// Bytes of the conversation file, and the turns in it, last mirrored.
    pub(crate) conversation: u64,
    pub(crate) turns: usize,
}

pub(crate) fn session_id() -> String {
    kaos_core::sessions::Session::new("", "").id
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct State {
    pub(crate) offset: i64,
    pub(crate) chats: BTreeMap<i64, Chat>,
    pub(crate) jobs: Vec<JobInfo>,
    pub(crate) plans: Vec<Plan>,
    pub(crate) seen: Seen,
}

impl State {
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| {
                "Invalid Telegram state; restore or remove the state file before restarting".into()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        config::private_write(path, &serde_json::to_vec(self).map_err(|e| e.to_string())?)
    }
}

/// UI and headless service share exactly the same supervisor.
pub struct Controller {
    pub snapshot: Arc<Mutex<Snapshot>>,
    pub stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    cancel: mpsc::Sender<String>,
}

impl Default for Controller {
    fn default() -> Self {
        let (cancel, _) = mpsc::channel();
        Self {
            snapshot: Arc::new(Mutex::new(Snapshot {
                status: "Stopped".into(),
                ..Snapshot::default()
            })),
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
            cancel,
        }
    }
}

impl Controller {
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap().clone()
    }
    pub fn busy(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }
    pub fn start(&mut self, config: &Config) -> Result<(), String> {
        if self.busy() {
            return Err("Stop the bot before starting it again".into());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let config = config.effective()?;
        let exe = executable()?;
        self.stop.store(false, Ordering::Relaxed);
        let (cancel, receive) = mpsc::channel();
        self.cancel = cancel;
        let shared = self.snapshot.clone();
        let stop = self.stop.clone();
        {
            let mut s = shared.lock().unwrap();
            s.running = true;
            s.status = "Connecting…".into();
        }
        self.worker = Some(thread::spawn(move || {
            let result = serve(&config, &exe, shared.clone(), stop, receive);
            let mut s = shared.lock().unwrap();
            s.running = false;
            s.status = match result {
                Ok(()) => "Stopped".into(),
                Err(e) => format!("Stopped: {}", config.redact(&e)),
            };
            let status = s.status.clone();
            s.events.push_back(status);
        }));
        Ok(())
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn cancel(&self, id: &str) {
        let _ = self.cancel.send(id.into());
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn event(shared: &Arc<Mutex<Snapshot>>, message: String) {
    let mut s = shared.lock().unwrap();
    while s.events.len() >= 200 {
        s.events.pop_front();
    }
    s.events.push_back(message);
}

pub(crate) struct ActiveJob {
    chat: i64,
    cancel: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

pub(crate) enum Payload {
    Text { text: String, html: bool },
    Photo { png: Vec<u8>, caption: String },
    Document { name: String, bytes: Vec<u8> },
}

pub(crate) struct Outgoing {
    pub(crate) chat: i64,
    pub(crate) payload: Payload,
    pub(crate) keyboard: Option<Value>,
    attempts: u8,
}

/// An Abraxas turn this bot started, and the message that shows it live.
pub(crate) struct Live {
    pub(crate) chat: i64,
    pub(crate) turn: abraxas::Turn,
    pub(crate) status_message: Option<i64>,
    pub(crate) started: Instant,
    pub(crate) steps: usize,
    pub(crate) status: kaos_agent::progress::Status,
    pub(crate) line: String,
    /// The mind's latest thought, as the window shows it under the steps.
    pub(crate) thought: String,
    pub(crate) shown: String,
    pub(crate) next_edit: Instant,
    pub(crate) next_action: Instant,
    pub(crate) trace: Vec<String>,
}

pub(crate) struct Service<'a> {
    pub(crate) config: &'a Config,
    pub(crate) exe: &'a Path,
    pub(crate) api: Api,
    pub(crate) state: State,
    pub(crate) state_path: PathBuf,
    pub(crate) shared: Arc<Mutex<Snapshot>>,
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) active: BTreeMap<String, ActiveJob>,
    pub(crate) complete: mpsc::Sender<(String, String)>,
    pub(crate) outbox: VecDeque<Outgoing>,
    pub(crate) next_send: Instant,
    pub(crate) live: Option<Live>,
    /// The last finished turn's steps, per chat, for /trace.
    pub(crate) traces: BTreeMap<i64, String>,
    /// `/btw` side questions on their way: answered beside the turn, never in it.
    pub(crate) btws: Vec<(i64, mpsc::Receiver<Result<String, String>>)>,
    /// Messages written while Abraxas was working, oldest first: each its
    /// own turn once the one before has finished, as the window's Queue.
    pub(crate) queued: std::collections::VecDeque<(i64, String)>,
    pub(crate) next_watch: Instant,
    pub(crate) started: Instant,
}

pub(crate) fn poller_lock() -> Result<File, String> {
    let dir = config::directory()?;
    config::private_dir(&dir)?;
    let lock_path = dir.join("poller.lock");
    let mut options = fs::OpenOptions::new();
    options.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = options.open(&lock_path).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "The Telegram bot is already running in another terminal or window")?;
    Ok(lock)
}

fn serve(
    config: &Config,
    exe: &Path,
    shared: Arc<Mutex<Snapshot>>,
    stop: Arc<AtomicBool>,
    cancel: mpsc::Receiver<String>,
) -> Result<(), String> {
    let dir = config::directory()?;
    let _lock = poller_lock()?;
    let api = Api::new(&config.token);
    let username = api.identity().map_err(|e| e.to_string())?;
    let webhook = api
        .call("getWebhookInfo", json!({}))
        .map_err(|e| e.to_string())?;
    if webhook["url"].as_str().is_some_and(|url| !url.is_empty()) {
        return Err(
            "This bot has a webhook. Run `kaos telegram reset-webhook` to switch it to polling"
                .into(),
        );
    }
    api.call("setMyCommands", json!({"commands": command::COMMANDS.iter().map(|(command,description)| json!({"command":command,"description":description})).collect::<Vec<_>>()})).map_err(|e| e.to_string())?;
    // Who the bot is, in the profile Telegram shows before the first message.
    // Best effort: a profile that cannot be set must not stop the bot.
    let _ = api.call(
        "setMyShortDescription",
        json!({"short_description": "Abraxas — the mind of your Kaos multiverse."}),
    );
    let _ = api.call("setMyDescription", json!({"description": "Abraxas, the mind of your Kaos multiverse. Talk to it as on Home: it reads every Pleroma, delegates to its beings, proposes rites for you to apply, and draws what it finds. Only approved users can use it; send /start for your user ID."}));
    let bot_id = config.token.split(':').next().unwrap_or_default();
    let state_path = dir.join(format!("state-{bot_id}.json"));
    let mut state = State::load(&state_path)?;
    for job in &mut state.jobs {
        if job.status == "running" {
            job.status = "interrupted (bot restarted)".into();
        }
    }
    state.save(&state_path)?;
    let (send, receive) = mpsc::channel();
    let mut service = Service::new(config, exe, api, state, state_path, shared, stop, send);
    let connected = if config.allowed_users.is_empty() {
        format!("Connected as @{username} · setup: send /start for your ID · KAOS controls locked")
    } else {
        format!("Connected as @{username}")
    };
    service.shared.lock().unwrap().status = connected.clone();
    event(
        &service.shared,
        format!(
            "@{username} listening for {} approved user(s)",
            config.allowed_users.len()
        ),
    );
    let mut next_poll = Instant::now();
    while !service.stop.load(Ordering::Relaxed) {
        for id in cancel.try_iter() {
            service.cancel_jobs(&id, None);
        }
        for (id, status) in receive.try_iter() {
            service.finished(&id, status)?;
        }
        service.pump();
        service.collect_btws();
        service.watch();
        service.publish();
        service.flush();
        if Instant::now() < next_poll {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        // Short polls while a turn is live, so its status line keeps moving.
        let wait = if service.outbox.is_empty() && service.live.is_none() {
            3
        } else {
            1
        };
        match service.api.updates(service.state.offset, wait) {
            Ok(updates) => {
                service.shared.lock().unwrap().status = connected.clone();
                for update in updates {
                    if service.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some(id) = update["update_id"].as_i64() else {
                        continue;
                    };
                    if id < service.state.offset {
                        continue;
                    }
                    // Persist acknowledgement BEFORE effects: a restart must never
                    // execute an old command a second time.
                    service.state.offset = id.saturating_add(1);
                    service.state.save(&service.state_path)?;
                    service.dispatch_update(&update, id, &username);
                }
            }
            Err(error) => {
                if matches!(error.code, 401 | 404 | 409) {
                    return Err(error.to_string());
                }
                let text = format!("Reconnecting: {error}");
                service.shared.lock().unwrap().status = text.clone();
                event(&service.shared, text);
                next_poll = Instant::now() + Duration::from_secs(error.retry_after);
            }
        }
    }
    Ok(())
}

impl<'a> Service<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        config: &'a Config,
        exe: &'a Path,
        api: Api,
        state: State,
        state_path: PathBuf,
        shared: Arc<Mutex<Snapshot>>,
        stop: Arc<AtomicBool>,
        complete: mpsc::Sender<(String, String)>,
    ) -> Self {
        Self {
            config,
            exe,
            api,
            state,
            state_path,
            shared,
            stop,
            active: BTreeMap::new(),
            complete,
            outbox: VecDeque::new(),
            next_send: Instant::now(),
            live: None,
            traces: BTreeMap::new(),
            btws: Vec::new(),
            queued: std::collections::VecDeque::new(),
            next_watch: Instant::now(),
            started: Instant::now(),
        }
    }
}

impl Service<'_> {
    fn dispatch_update(&mut self, update: &Value, id: i64, username: &str) {
        if let Some(user) = command::identity_request(update, username) {
            let approved = self.config.allowed_users.contains(&user);
            self.reply(
                user,
                &command::identity_reply(user, approved),
                approved.then(Self::menu),
            );
            event(
                &self.shared,
                format!(
                    "Telegram user ID: {user} · {}",
                    if approved {
                        "approved"
                    } else {
                        "awaiting local approval"
                    }
                ),
            );
            return;
        }
        if let Some(input) = command::incoming(update, &self.config.allowed_users, username) {
            if let Some(callback) = &input.callback {
                if let Err(e) = self
                    .api
                    .call("answerCallbackQuery", json!({"callback_query_id":callback}))
                {
                    event(&self.shared, e.to_string());
                }
            }
            let chat = input.chat;
            if let Err(error) = self.handle(input, id) {
                self.reply(chat, &error, None);
            }
        }
    }

    pub(crate) fn publish(&self) {
        let mut shared = self.shared.lock().unwrap();
        shared.jobs = self.state.jobs.clone();
        shared.working = self.live.is_some() || !self.active.is_empty() || !self.outbox.is_empty();
    }

    fn queue(&mut self, chat: i64, payload: Payload, keyboard: Option<Value>) {
        // Backpressure is checked before accepting remote jobs too.
        if self.outbox.len() >= 256 {
            event(
                &self.shared,
                "Telegram reply queue full; output remains in job logs".into(),
            );
            return;
        }
        self.outbox.push_back(Outgoing {
            chat,
            payload,
            keyboard,
            attempts: 0,
        });
    }

    /// Plain text, cut to Telegram's size. Buttons ride on the last part only.
    pub(crate) fn reply(&mut self, chat: i64, text: &str, keyboard: Option<Value>) {
        let parts = api::chunks(&self.config.redact(text));
        let last = parts.len().saturating_sub(1);
        for (index, part) in parts.into_iter().enumerate() {
            let keys = if index == last {
                keyboard.clone()
            } else {
                None
            };
            self.queue(
                chat,
                Payload::Text {
                    text: part,
                    html: false,
                },
                keys,
            );
        }
    }

    /// Markdown as Abraxas writes it: set as Telegram HTML, with its picture
    /// fences drawn and sent as photos in reading order.
    pub(crate) fn say(&mut self, chat: i64, markdown: &str, keyboard: Option<Value>) {
        let parts = markup::render(&self.config.redact(markdown));
        let last = parts.len().saturating_sub(1);
        if parts.is_empty() {
            if keyboard.is_some() {
                self.reply(chat, "…", keyboard);
            }
            return;
        }
        for (index, part) in parts.into_iter().enumerate() {
            let keys = if index == last {
                keyboard.clone()
            } else {
                None
            };
            match part {
                Part::Text(html) => self.queue(
                    chat,
                    Payload::Text {
                        text: html,
                        html: true,
                    },
                    keys,
                ),
                Part::Picture(visual) => self.picture(chat, &visual, keys),
            }
        }
    }

    /// HTML already balanced by the caller, in one message.
    pub(crate) fn html(&mut self, chat: i64, html: &str, keyboard: Option<Value>) {
        self.queue(
            chat,
            Payload::Text {
                text: self.config.redact(html),
                html: true,
            },
            keyboard,
        );
    }

    pub(crate) fn picture(&mut self, chat: i64, visual: &Visual, keyboard: Option<Value>) {
        match crate::draw::png(visual) {
            Ok(png) => {
                let caption =
                    markup::escape(&visual.caption().chars().take(200).collect::<String>());
                self.queue(chat, Payload::Photo { png, caption }, keyboard);
            }
            Err(error) => self.reply(
                chat,
                &format!("Could not draw {}: {error}", visual.caption()),
                keyboard,
            ),
        }
    }

    pub(crate) fn file(&mut self, chat: i64, name: &str, bytes: Vec<u8>) {
        self.queue(
            chat,
            Payload::Document {
                name: name.into(),
                bytes,
            },
            None,
        );
    }

    pub(crate) fn flush(&mut self) {
        if Instant::now() < self.next_send {
            return;
        }
        let Some(mut item) = self.outbox.pop_front() else {
            return;
        };
        let keyboard = item.keyboard.clone();
        let result = match &item.payload {
            Payload::Text { text, html } => self
                .api
                .message(item.chat, text, *html, keyboard)
                .map(|_| ()),
            Payload::Photo { png, caption } => {
                let _ = self.api.action(item.chat, "upload_photo");
                self.api.photo(item.chat, png, caption, keyboard)
            }
            Payload::Document { name, bytes } => self.api.document(item.chat, name, bytes),
        };
        self.next_send = Instant::now() + Duration::from_millis(500);
        if let Err(error) = result {
            // Markup Telegram cannot read is sent again as the text it holds.
            if error.markup() {
                if let Payload::Text { text, html: true } = &item.payload {
                    let plain = markup::plain(text);
                    item.payload = Payload::Text {
                        text: plain,
                        html: false,
                    };
                    self.outbox.push_front(item);
                    return;
                }
            }
            event(
                &self.shared,
                format!("Reply to {} failed: {error}", item.chat),
            );
            if (error.code == 429 || error.code == 0 || error.code >= 500) && item.attempts < 5 {
                item.attempts += 1;
                self.outbox.push_front(item);
                self.next_send = Instant::now() + Duration::from_secs(error.retry_after);
            }
        }
    }

    pub(crate) fn menu() -> Value {
        json!({"inline_keyboard":[
            [{"text":"Dashboard","callback_data":"/dashboard"},{"text":"Needs you","callback_data":"/inbox"}],
            [{"text":"Roster","callback_data":"/roster"},{"text":"Map","callback_data":"/map"}],
            [{"text":"Tokens","callback_data":"/tokens"},{"text":"Activity","callback_data":"/activity"}],
            [{"text":"Schedules","callback_data":"/schedules"},{"text":"History","callback_data":"/history"}],
            [{"text":"New conversation","callback_data":"/new"},{"text":"Help","callback_data":"/help"}]
        ]})
    }

    pub(crate) fn chat(&mut self, chat_id: i64) -> Chat {
        self.state
            .chats
            .entry(chat_id)
            .or_insert_with(|| Chat::new(self.config))
            .clone()
    }

    pub(crate) fn save(&self) -> Result<(), String> {
        self.state.save(&self.state_path)
    }

    fn handle(&mut self, input: Incoming, update: i64) -> Result<(), String> {
        let chat_id = input.chat;
        let chat = self.chat(chat_id);
        if let Some((id, name, size)) = input.file {
            if size > api::FILE_LIMIT {
                return Err("File exceeds 20 MiB".into());
            }
            let bytes = self.api.download(&id)?;
            let dir = upload_directory(&chat.workspace)?;
            let path = dir.join(format!("{update}-{}", api::safe_filename(&name)));
            config::private_file(&path)?
                .write_all(&bytes)
                .map_err(|e| e.to_string())?;
            // A caption is the person talking about the file: it goes to
            // Abraxas with the saved path. No caption, nothing runs.
            if input.text.trim().is_empty() || input.text.starts_with('/') {
                self.reply(
                    chat_id,
                    &format!("Saved {}\nMention it in your next message, or add a caption to hand it to Abraxas.", path.display()),
                    None,
                );
            } else {
                let request = format!(
                    "{}\n\n(The person sent a file from Telegram, saved at {})",
                    input.text.trim(),
                    path.display()
                );
                self.converse(chat_id, update, &request)?;
            }
            return Ok(());
        }
        let (head, rest) = command::split_head(&input.text);
        if head.starts_with('/') && self.command(chat_id, update, head, rest, &input)? {
            return Ok(());
        }
        match head {
            "/jobs" => {
                let text = self
                    .state
                    .jobs
                    .iter()
                    .rev()
                    .filter(|job| job.chat == chat_id)
                    .take(20)
                    .map(|j| format!("{} · {} · {}", j.id, j.status, j.command))
                    .collect::<Vec<_>>()
                    .join("\n");
                self.reply(
                    chat_id,
                    if text.is_empty() {
                        "No bot jobs yet"
                    } else {
                        &text
                    },
                    None,
                );
            }
            "/cancel" => {
                if rest.is_empty() {
                    return Err("Usage: /cancel JOB_ID|all".into());
                }
                let count = self.cancel_jobs(rest, Some(chat_id));
                self.reply(chat_id, &format!("Cancellation requested for {count} job(s). /processes stop ID controls detached runs."), None);
            }
            "/log" => {
                let (id, mode) = command::split_head(rest);
                let job = self
                    .state
                    .jobs
                    .iter()
                    .find(|j| j.id == id && j.chat == chat_id)
                    .ok_or("No such bot job; use /jobs")?;
                let text = read_log(&job.log)?;
                if mode == "full" {
                    let bytes = self.config.redact(&text).into_bytes();
                    self.file(chat_id, &format!("{id}.txt"), bytes);
                } else {
                    self.reply(chat_id, &tail(&text, 10000), None);
                }
            }
            "/cd" | "/model" => {
                if self.active.values().any(|j| j.chat == chat_id) {
                    return Err("Wait for this chat's job to finish, or /cancel it, before changing its session".into());
                }
                let current = self.state.chats.get_mut(&chat_id).unwrap();
                let answer = match head {
                    "/cd" if rest.is_empty() => current.workspace.display().to_string(),
                    "/cd" => {
                        let args = command::words(rest)?;
                        if args.len() != 1 {
                            return Err("Usage: /cd PATH (quote spaces)".into());
                        }
                        let path = current
                            .workspace
                            .join(&args[0])
                            .canonicalize()
                            .map_err(|e| e.to_string())?;
                        if !path.is_dir() {
                            return Err("Workspace must be a directory".into());
                        }
                        current.workspace = path;
                        current.session = session_id();
                        format!(
                            "Workspace: {} · new conversation",
                            current.workspace.display()
                        )
                    }
                    "/model" if rest.is_empty() => format!(
                        "Model: {} (Abraxas and the workspace agents in this chat)",
                        if current.model.is_empty() {
                            "Kaos default"
                        } else {
                            &current.model
                        }
                    ),
                    _ => {
                        current.model = if rest == "default" {
                            String::new()
                        } else {
                            rest.to_string()
                        };
                        current.session = session_id();
                        "Model saved for this chat: Abraxas's next turn and the workspace agents use it.".into()
                    }
                };
                self.save()?;
                self.reply(chat_id, &answer, None);
            }
            "/get" => {
                let args = command::words(rest)?;
                if args.len() != 1 {
                    return Err("Usage: /get PATH (quote spaces)".into());
                }
                let path = workspace_file(&chat.workspace, &args[0])?;
                let mut bytes = Vec::new();
                File::open(&path)
                    .map_err(|e| e.to_string())?
                    .take(api::FILE_LIMIT + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() as u64 > api::FILE_LIMIT {
                    return Err("File exceeds 20 MiB".into());
                }
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("file")
                    .to_string();
                self.file(chat_id, &name, bytes);
            }
            "" => self.reply(
                chat_id,
                "Send text, a document or a photo. /help lists the controls.",
                None,
            ),
            _ if input.text.starts_with('/') => {
                let args = command::cli(&input.text)?;
                self.launch(chat_id, update, args, chat)?;
            }
            _ => self.converse(chat_id, update, &input.text)?,
        }
        Ok(())
    }

    pub(crate) fn launch(
        &mut self,
        chat_id: i64,
        update: i64,
        args: Vec<String>,
        chat: Chat,
    ) -> Result<(), String> {
        // Reserve one slot for process control so a full worker pool cannot
        // prevent an owner from pausing, answering or stopping a detached run.
        let control = is_process_control(&args);
        if self.active.len() >= self.config.max_jobs + usize::from(control) {
            return Err("All bot job slots are busy. Use /jobs or /cancel.".into());
        }
        if self.outbox.len() > 200 {
            return Err("Telegram replies are backed up; retry after they are delivered".into());
        }
        // Chat providers keep mutable session state. Serialize conversation
        // turns, but allow control commands (especially stop/input) alongside.
        let conversational = args.first().is_some_and(|a| a == "chat");
        if conversational
            && self.state.jobs.iter().any(|j| {
                j.chat == chat_id && j.command == "chat" && self.active.contains_key(&j.id)
            })
        {
            return Err("This conversation is already working. Use /jobs or /cancel, then send the next turn.".into());
        }
        let id = format!("{chat_id}-{update}");
        let bot_id = self.config.token.split(':').next().unwrap_or_default();
        let dir = self
            .state_path
            .parent()
            .ok_or("Missing state directory")?
            .join(format!("logs-{bot_id}"));
        config::private_dir(&dir)?;
        let log = dir.join(format!("{id}.log"));
        let file = config::private_file(&log)?;
        let mut command = Command::new(self.exe);
        command
            .args(&args)
            .current_dir(&chat.workspace)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // A bot launched from another Kaos surface must not inherit that
        // surface's private session, input channels or supervisor transports.
        for (key, _) in std::env::vars_os() {
            let key_text = key.to_string_lossy();
            if key_text.starts_with("KAOS_TELEGRAM_")
                || matches!(
                    key_text.as_ref(),
                    "KAOS_SESSION"
                        | "KAOS_RESUME"
                        | "KAOS_RAW_CHAT_TASK_STDIN"
                        | "KAOS_CHAT_TRACE"
                        | "KAOS_FOLD"
                        | "KAOS_PAUSE_ON_TRANSIENT"
                        | "KAOS_RUN_PROCESS_GROUP"
                        | "KAOS_RUN_SANDBOX"
                        | "KAOS_AGENT_INBOX"
                        | "KAOS_REBIS_CHECKPOINT"
                        | "KAOS_REBIS_DIRECTIVE"
                        | "KAOS_REBIS_INLET"
                        | "KAOS_REBIS_NEST"
                        | "KAOS_REBIS_STOP"
                        | "KAOS_REBIS_PAUSE"
                        | "KAOS_REBIS_JOURNAL"
                )
            {
                command.env_remove(&key);
            }
        }
        command
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("KAOS_CHAT_OUTPUT", "1");
        // A chat in an imaginary plane runs everything sealed inside it.
        if let Some(plane) = chat
            .plane
            .as_deref()
            .and_then(|id| kaos_universe::plane::Plane::find(id).ok())
        {
            plane.touch();
            command.envs(plane.env()).current_dir(&plane.dir);
        }
        if !chat.model.is_empty() {
            command.env("KAOS_MODEL", &chat.model);
        }
        if conversational {
            command.env("KAOS_SESSION", &chat.session);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let other = file.try_clone().map_err(|e| e.to_string())?;
        let mut child = command
            .spawn()
            .map_err(|e| format!("Could not start Kaos: {e}"))?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let out = capture(stdout, file);
        let err = capture(stderr, other);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancellation = cancel.clone();
        let stop = self.stop.clone();
        let tx = self.complete.clone();
        let job_id = id.clone();
        let timeout = self.config.timeout_secs;
        let worker = thread::spawn(move || {
            let start = Instant::now();
            let status = loop {
                if cancellation.load(Ordering::Relaxed)
                    || stop.load(Ordering::Relaxed)
                    || start.elapsed().as_secs() >= timeout
                {
                    kill_group(&mut child);
                    break if start.elapsed().as_secs() >= timeout {
                        "timed out".into()
                    } else {
                        "cancelled".into()
                    };
                }
                match child.try_wait() {
                    Ok(Some(status)) => {
                        break if status.success() {
                            "completed".into()
                        } else {
                            format!("failed ({status})")
                        }
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(100)),
                    Err(e) => {
                        kill_group(&mut child);
                        break format!("failed: {e}");
                    }
                }
            };
            // A background grandchild must not keep our pipe readers alive.
            let drain = Instant::now();
            while (!out.is_finished() || !err.is_finished())
                && drain.elapsed() < Duration::from_secs(2)
            {
                thread::sleep(Duration::from_millis(10));
            }
            if !out.is_finished() || !err.is_finished() {
                kill_group(&mut child);
            }
            if out.is_finished() {
                let _ = out.join();
            }
            if err.is_finished() {
                let _ = err.join();
            }
            let _ = tx.send((job_id, status));
        });
        self.active.insert(
            id.clone(),
            ActiveJob {
                chat: chat_id,
                cancel,
                worker,
            },
        );
        self.state.jobs.push(JobInfo {
            id: id.clone(),
            chat: chat_id,
            command: args[0].clone(),
            status: "running".into(),
            log,
        });
        if self.state.jobs.len() > 100 {
            if let Some(at) = self
                .state
                .jobs
                .iter()
                .position(|j| !self.active.contains_key(&j.id))
            {
                let old = self.state.jobs.remove(at);
                let _ = fs::remove_file(old.log);
            }
        }
        self.state.save(&self.state_path)?;
        event(&self.shared, format!("Started {id} · {}", args[0]));
        self.reply(chat_id, &format!("Started {id} · {}\n/log {id} reads output.", args[0]), Some(json!({"inline_keyboard":[[{"text":"Log","callback_data":format!("/log {id}")},{"text":"Cancel","callback_data":format!("/cancel {id}")}]]})));
        Ok(())
    }
    pub(crate) fn cancel_jobs(&self, id: &str, chat: Option<i64>) -> usize {
        let mut count = 0;
        for (key, job) in &self.active {
            if (id == "all" || key == id) && chat.is_none_or(|c| job.chat == c) {
                job.cancel.store(true, Ordering::Relaxed);
                count += 1;
            }
        }
        count
    }
    fn finished(&mut self, id: &str, status: String) -> Result<(), String> {
        if let Some(job) = self.active.remove(id) {
            let _ = job.worker.join();
        }
        let Some(info) = self.state.jobs.iter_mut().find(|j| j.id == id) else {
            return Ok(());
        };
        info.status = status.clone();
        let chat = info.chat;
        let log = info.log.clone();
        self.state.save(&self.state_path)?;
        event(&self.shared, format!("{id} · {status}"));
        let output = read_log(&log).unwrap_or_else(|e| format!("Could not read log: {e}"));
        self.reply(
            chat,
            &format!("{id} · {status}\n\n{}", tail(&output, 10000)),
            None,
        );
        if output.chars().count() > 10000 {
            self.reply(
                chat,
                &format!(
                    "Output shortened. /log {id} full downloads the retained log (up to 4 MiB)."
                ),
                None,
            );
        }
        Ok(())
    }
}

impl Drop for Service<'_> {
    fn drop(&mut self) {
        if let Some(live) = self.live.take() {
            live.turn.cancel.store(true, Ordering::Relaxed);
            // The supervisor records the stop in the conversation; wait for it
            // so the next start does not race a half-written session.
            let outcome = match live.turn.done.recv_timeout(Duration::from_secs(10)) {
                Ok(Ok(vision)) => Ok(vision),
                _ => Err(
                    "Stopped: the bot stopped or restarted mid-turn. Send it again to carry on."
                        .into(),
                ),
            };
            // Said in the chat, so its status line does not spin on forever.
            self.finish(live, outcome);
        }
        for (chat, text) in std::mem::take(&mut self.queued) {
            self.reply(
                chat,
                &format!(
                    "Not taken up — the bot stopped before it: {}",
                    text.chars().take(200).collect::<String>()
                ),
                None,
            );
        }
        // What is left to say, briefly: a stopping bot must not hang on it.
        let until = Instant::now() + Duration::from_secs(5);
        while !self.outbox.is_empty() && Instant::now() < until {
            self.next_send = Instant::now();
            self.flush();
        }
        for job in self.active.values() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        for (_, job) in std::mem::take(&mut self.active) {
            let _ = job.worker.join();
        }
        for info in &mut self.state.jobs {
            if info.status == "running" {
                info.status = "cancelled (bot stopped)".into();
            }
        }
        let _ = self.state.save(&self.state_path);
        self.publish();
    }
}

fn capture(mut input: impl Read + Send + 'static, mut file: File) -> JoinHandle<()> {
    thread::spawn(move || {
        let _ = std::io::copy(&mut input.by_ref().take(LOG_LIMIT), &mut file);
        let mut byte = [0];
        if input.read(&mut byte).unwrap_or(0) > 0 {
            let _ = file.write_all(b"\n[output limit reached; remaining stream discarded]\n");
            let _ = std::io::copy(&mut input, &mut std::io::sink());
        }
    })
}

fn kill_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn read_log(path: &Path) -> Result<String, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(LOG_LIMIT * 2 + 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(strip_ansi(&String::from_utf8_lossy(&bytes)))
}

pub fn tail(text: &str, count: usize) -> String {
    text.chars()
        .rev()
        .take(count)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

fn strip_ansi(text: &str) -> String {
    let mut chars = text.chars().peekable();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next() == Some('\\')) {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else if !ch.is_control() || matches!(ch, '\n' | '\t') {
            out.push(ch);
        }
    }
    out
}

fn workspace_file(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !path.starts_with(&root) || !path.is_file() {
        return Err("Choose a regular file inside this chat's workspace".into());
    }
    Ok(path)
}

fn upload_directory(root: &Path) -> Result<PathBuf, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut dir = root.clone();
    for component in [".kaos", "telegram", "uploads"] {
        dir.push(component);
        // Reject existing symlinks before creating anything under them.
        match fs::symlink_metadata(&dir) {
            Ok(meta) if !meta.is_dir() || meta.file_type().is_symlink() => {
                return Err("Upload directory must contain only real workspace directories".into())
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&dir).map_err(|e| e.to_string())?;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    config::private_dir(&dir)?;
    Ok(dir)
}

fn is_process_control(args: &[String]) -> bool {
    matches!(
        args.first().map(String::as_str),
        Some("processes" | "ps" | "jobs")
    ) && matches!(
        args.get(1).map(String::as_str),
        None | Some(
            "list"
                | "ls"
                | "log"
                | "tail"
                | "pause"
                | "resume"
                | "continue"
                | "input"
                | "answer"
                | "stop"
                | "kill"
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    #[test]
    fn start_queues_an_id_reply_before_approval_without_creating_a_chat_or_job() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-telegram-setup-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        for approved in [false, true] {
            let config = Config {
                token: "123:abcdefghijklmnopqrstuvwxyz".into(),
                allowed_users: if approved { vec![42] } else { vec![] },
                ..Config::default()
            };
            let (send, _) = mpsc::channel();
            let mut service = Service::new(
                &config,
                Path::new("unused-during-setup"),
                Api::new(&config.token),
                State::default(),
                dir.join("state.json"),
                Arc::new(Mutex::new(Snapshot::default())),
                Arc::new(AtomicBool::new(false)),
                send,
            );
            let mut update = json!({"message": {"from": {"id": 42, "is_bot": false}, "chat": {"id":42,"type":"private"}, "text":"/start@kaos_bot"}});
            for text in ["/start@kaos_bot", "/id"] {
                update["message"]["text"] = json!(text);
                service.dispatch_update(&update, 1, "kaos_bot");
                let response = service
                    .outbox
                    .pop_front()
                    .expect("setup must send a reply in Telegram");
                assert_eq!(response.chat, 42);
                let Payload::Text { text, .. } = &response.payload else {
                    panic!("a text reply")
                };
                assert!(text.contains("Your Telegram user ID: 42"));
                assert_eq!(response.keyboard.is_some(), approved);
            }
            if !approved {
                update["message"]["text"] = json!("/kaos config list");
                service.dispatch_update(&update, 2, "kaos_bot");
                assert!(service.outbox.is_empty());
                assert!(
                    config.allowed_users.is_empty(),
                    "ID discovery must never approve the sender"
                );
            }
            assert!(service.state.chats.is_empty());
            assert!(service.state.jobs.is_empty());
            assert!(service.active.is_empty());
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn terminal_controls_do_not_leak_into_messages() {
        assert_eq!(
            strip_ansi("\x1b[32mhello\x1b[0m\x1b]52;c;secret\x07\nworld"),
            "hello\nworld"
        );
        assert_eq!(tail("a🌀bc", 3), "🌀bc");
    }
    #[test]
    fn file_downloads_reject_parent_paths_and_symlinks() {
        let temp = std::env::temp_dir().join(format!(
            "kaos-telegram-paths-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(temp.join("workspace")).unwrap();
        fs::write(temp.join("private"), "secret").unwrap();
        fs::write(temp.join("workspace/good"), "ok").unwrap();
        assert!(workspace_file(&temp.join("workspace"), "good").is_ok());
        assert!(workspace_file(&temp.join("workspace"), "../private").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(temp.join("private"), temp.join("workspace/link")).unwrap();
            assert!(workspace_file(&temp.join("workspace"), "link").is_err());
            std::os::unix::fs::symlink(&temp, temp.join("workspace/.kaos")).unwrap();
            assert!(upload_directory(&temp.join("workspace")).is_err());
            assert!(!temp.join("telegram").exists());
        }
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn jobs_execute_literal_arguments_survive_state_reload_and_cancel_process_groups() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "kaos-telegram-jobs-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        config::private_dir(&dir).unwrap();
        let executable = dir.join("fake-kaos");
        fs::write(&executable, "#!/bin/sh\nif [ \"$1\" = chat ]; then\n  echo started\n  sleep 30 &\n  echo $! > descendant\n  wait\nelse\n  printf '%s\\n' \"$@\"\nfi\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let config = Config {
            token: "123:abcdefghijklmnopqrstuvwxyz".into(),
            allowed_users: vec![42],
            workspace: dir.clone(),
            max_jobs: 1,
            timeout_secs: 10,
            ..Config::default()
        };
        let (send, receive) = mpsc::channel();
        let mut service = Service::new(
            &config,
            &executable,
            Api::new(&config.token),
            State::default(),
            dir.join("state.json"),
            Arc::new(Mutex::new(Snapshot::default())),
            Arc::new(AtomicBool::new(false)),
            send,
        );
        let literal = "$(touch SHOULD_NOT_EXIST) ; \"quoted\"";
        service
            .launch(
                42,
                1,
                vec!["cast".into(), literal.into()],
                Chat::new(&config),
            )
            .unwrap();
        let (id, status) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(status, "completed");
        service.finished(&id, status).unwrap();
        assert!(read_log(&service.state.jobs[0].log)
            .unwrap()
            .contains(literal));
        assert!(!dir.join("SHOULD_NOT_EXIST").exists());
        assert_eq!(
            State::load(&service.state_path).unwrap().jobs[0].status,
            "completed"
        );

        service
            .launch(
                42,
                2,
                vec!["chat".into(), "wait".into()],
                Chat::new(&config),
            )
            .unwrap();
        // A saturated pool still accepts detached-process controls.
        assert!(service
            .launch(
                42,
                3,
                vec!["processes".into(), "stop".into(), "example".into()],
                Chat::new(&config)
            )
            .is_ok());
        assert!(service
            .launch(
                42,
                4,
                vec!["cast".into(), "busy".into()],
                Chat::new(&config)
            )
            .is_err());
        let (id, status) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(id, "42-3");
        service.finished(&id, status).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !dir.join("descendant").exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(dir.join("descendant").exists());
        assert_eq!(service.cancel_jobs("42-2", Some(7)), 0);
        assert_eq!(service.cancel_jobs("42-2", Some(42)), 1);
        let (id, status) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(status, "cancelled");
        service.finished(&id, status).unwrap();
        #[cfg(target_os = "linux")]
        {
            let pid = fs::read_to_string(dir.join("descendant")).unwrap();
            let stat = fs::read_to_string(format!("/proc/{}/stat", pid.trim())).unwrap_or_default();
            assert!(
                stat.is_empty()
                    || stat
                        .split_once(") ")
                        .is_some_and(|(_, rest)| rest.starts_with('Z')),
                "descendant is still running: {stat}"
            );
        }
        drop(service);
        fs::remove_dir_all(dir).unwrap();
    }
}
