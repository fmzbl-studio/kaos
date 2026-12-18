use crate::{
    config::{self, Config},
    runtime::{self, Snapshot},
    service,
};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
    sync::mpsc,
    time::Duration,
};

pub(crate) const LABELS: [&str; 6] = [
    "Bot token",
    "Approved user IDs",
    "Workspace",
    "Model (empty = Kaos default)",
    "Concurrent jobs (1–16)",
    "Job timeout (seconds)",
];

/// A screen over the background service: it starts, stops and watches the
/// bot, and closing it leaves the bot running.
pub(crate) struct App {
    pub(crate) fields: [String; 6],
    /// The service as last read; refreshed a few times a second.
    pub(crate) service: Option<service::State>,
    pub(crate) read_at: std::time::Instant,
    /// A restart asked of the service, until it is done (Restart).
    pub(crate) restart: bool,
    restarting: String,
    pub(crate) autostart: bool,
    pub(crate) notice: String,
    pub(crate) probe: Option<mpsc::Receiver<Result<String, String>>>,
    pub(crate) selected_job: Option<String>,
    pub(crate) log: String,
    /// The window's look at Abraxas and its multiverse, read off the frame.
    pub(crate) glance: crate::window::Glances,
}

impl App {
    pub(crate) fn new() -> Result<Self, String> {
        let c = Config::load()?;
        let service = service::read();
        let notice = match service.as_ref().filter(|s| s.alive()) {
            Some(state) => format!("The bot is running in the background (process {}). Closing this screen leaves it running.", state.pid),
            None => "Paste your BotFather token and save to start ID discovery. Send /start to the bot to receive your user ID.".into(),
        };
        Ok(Self {
            fields: Self::fields(&c),
            service,
            read_at: std::time::Instant::now(),
            restart: false,
            restarting: String::new(),
            autostart: service::autostart(),
            notice,
            probe: None,
            selected_job: None,
            log: String::new(),
            glance: Default::default(),
        })
    }
    fn fields(c: &Config) -> [String; 6] {
        [
            c.token.clone(),
            c.allowed_users
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            c.workspace.display().to_string(),
            c.model.clone(),
            c.max_jobs.to_string(),
            c.timeout_secs.to_string(),
        ]
    }
    fn config(&self) -> Result<Config, String> {
        Ok(Config {
            token: self.fields[0].trim().into(),
            allowed_users: config::parse_users(&self.fields[1])?,
            workspace: PathBuf::from(self.fields[2].trim()),
            model: self.fields[3].trim().into(),
            max_jobs: self.fields[4]
                .parse()
                .map_err(|_| "Concurrent jobs must be a number")?,
            timeout_secs: self.fields[5]
                .parse()
                .map_err(|_| "Timeout must be a number")?,
        })
    }
    pub(crate) fn running(&self) -> bool {
        self.service.as_ref().is_some_and(service::State::alive)
    }
    pub(crate) fn snapshot(&self) -> Snapshot {
        match &self.service {
            Some(state) => {
                let mut snapshot = state.snapshot();
                if !snapshot.running && !self.restart {
                    snapshot.status = if state.status.starts_with("Stopped") {
                        state.status.clone()
                    } else {
                        "Not running".into()
                    };
                }
                snapshot
            }
            None => Snapshot {
                status: "Not running".into(),
                ..Snapshot::default()
            },
        }
    }
    pub(crate) fn save(&mut self) {
        let running = self.running();
        self.notice = match self.config().and_then(|c| {
            c.save()?;
            if c.effective()?.allowed_users.is_empty() && !running && self.probe.is_none() {
                service::start(&c.workspace)?;
                Ok("Saved. Starting ID discovery in the background: send /start to your bot to receive your Telegram user ID. Abraxas stays locked.".into())
            } else if running {
                Ok("Saved. Restart the bot to apply the changes.".into())
            } else {
                Ok("Saved. Start the bot to run it in the background.".into())
            }
        }) {
            Ok(message) => message,
            Err(e) => e,
        };
    }
    pub(crate) fn reload(&mut self) {
        match Config::load() {
            Ok(c) => {
                self.fields = Self::fields(&c);
                self.notice = "Reloaded saved settings".into();
            }
            Err(e) => self.notice = e,
        }
    }
    pub(crate) fn start(&mut self) {
        if self.probe.is_some() {
            self.notice = "Wait for the connection test to finish".into();
            return;
        }
        let running = self.running();
        self.notice = match self.config().and_then(|c| {
            c.save()?;
            c.effective()?;
            if let Some(name) = running.then(service::restart).transpose()?.flatten() {
                self.restart = true;
                self.restarting = name;
                Ok("Restarting: the bot stops its turn and jobs, then starts with the saved settings…".to_string())
            } else {
                let state = service::start(&c.workspace)?;
                Ok(format!("Started in the background (process {}). Closing this screen leaves it running.", state.pid))
            }
        }) {
            Ok(message) => message,
            Err(e) => e,
        };
        self.refresh();
    }
    pub(crate) fn stop(&mut self) {
        self.restart = false;
        self.notice = match service::stop() {
            Ok(true) => "Stopping: Abraxas's turn and bot jobs end; detached /run jobs remain in /processes.".into(),
            Ok(false) => "The bot is not running.".into(),
            Err(e) => e,
        };
    }
    pub(crate) fn cancel(&mut self, id: &str) {
        if let Err(e) = service::cancel(id) {
            self.notice = e;
        }
    }
    pub(crate) fn toggle_autostart(&mut self) {
        match service::set_autostart(!self.autostart) {
            Ok(message) => {
                self.autostart = !self.autostart;
                self.notice = message;
            }
            Err(e) => self.notice = e,
        }
    }
    fn refresh(&mut self) {
        self.service = service::read();
        self.read_at = std::time::Instant::now();
    }
    pub(crate) fn test(&mut self) {
        if self.probe.is_some() {
            return;
        }
        // Testing a token does not require an allowlist yet: it is how first
        // setup discovers the IDs that will go into that allowlist.
        let c = Config {
            token: self.fields[0].trim().into(),
            ..Config::default()
        };
        let (send, receive) = mpsc::channel();
        self.probe = Some(receive);
        std::thread::spawn(move || {
            let _ = send.send(crate::inspect(&c));
        });
        self.notice = "Testing connection and finding pending user IDs…".into();
    }
    pub(crate) fn tick(&mut self) {
        if self.read_at.elapsed() >= Duration::from_millis(400) {
            self.refresh();
        }
        if self.restart
            && self.running()
            && self
                .service
                .as_ref()
                .is_some_and(|s| s.restarted == self.restarting)
        {
            self.restart = false;
            self.notice = format!(
                "Restarted in the background (process {}).",
                self.service.as_ref().map_or(0, |s| s.pid)
            );
        } else if self.restart && !self.running() {
            // It ended instead of coming back: start it.
            self.restart = false;
            self.notice = match self.config().and_then(|c| service::start(&c.workspace)) {
                Ok(state) => format!("Restarted in the background (process {}).", state.pid),
                Err(e) => e,
            };
            self.refresh();
        }
        if let Some(probe) = &self.probe {
            match probe.try_recv() {
                Ok(result) => {
                    self.notice = result.unwrap_or_else(|e| e);
                    self.probe = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.notice = "Connection test stopped unexpectedly".into();
                    self.probe = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }
    pub(crate) fn select_job(&mut self, id: String) {
        if let Some(job) = self.snapshot().jobs.iter().find(|j| j.id == id) {
            let text = runtime::read_log(&job.log).unwrap_or_else(|e| e);
            self.log = self
                .config()
                .map(|mut c| {
                    c.token = crate::token(&c);
                    c.redact(&runtime::tail(&text, 20000))
                })
                .unwrap_or_else(|_| "Save valid settings to view output".into());
            self.selected_job = Some(id);
        }
    }
}

struct TerminalGuard;
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = crossterm::execute!(
            io::stdout(),
            crossterm::terminal::LeaveAlternateScreen,
            crossterm::event::DisableBracketedPaste,
            crossterm::cursor::Show
        );
    }
}

pub fn terminal() -> Result<(), String> {
    use crossterm::{
        event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
        terminal::{enable_raw_mode, EnterAlternateScreen},
    };
    use ratatui::{
        backend::CrosstermBackend,
        layout::{Constraint, Direction, Layout},
        style::{Color, Modifier, Style},
        text::{Line, Span},
        widgets::{Block, Borders, Paragraph, Wrap},
        Terminal,
    };
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("The bot configuration screen needs a terminal. Use `kaos telegram run` for a headless service or `kaos telegram help`.".into());
    }
    let mut app = App::new()?;
    enable_raw_mode().map_err(|e| e.to_string())?;
    let _guard = TerminalGuard;
    crossterm::execute!(
        io::stdout(),
        EnterAlternateScreen,
        event::EnableBracketedPaste
    )
    .map_err(|e| e.to_string())?;
    let mut terminal =
        Terminal::new(CrosstermBackend::new(io::stdout())).map_err(|e| e.to_string())?;
    let mut field = 0;
    let mut job_index = 0usize;
    let mut scroll = 0u16;
    loop {
        app.tick();
        let snapshot = app.snapshot();
        terminal.draw(|frame| {
            let areas = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(3), Constraint::Length(14), Constraint::Min(4), Constraint::Length(4), Constraint::Length(2)]).split(frame.area());
            frame.render_widget(Paragraph::new(format!("ABRAXAS / TELEGRAM  ·  {}", snapshot.status)).block(Block::default().borders(Borders::ALL)), areas[0]);
            let lines: Vec<Line> = LABELS.iter().enumerate().flat_map(|(i,label)| {
                let value = if i == 0 { "•".repeat(app.fields[i].chars().count().min(60)) } else { app.fields[i].clone() };
                let style = if i == field { Style::default().fg(Color::Black).bg(Color::White).add_modifier(Modifier::BOLD) } else { Style::default() };
                [Line::from(Span::styled(format!("{} {label}", if i == field { "›" } else { " " }), style)), Line::from(format!("  {value}"))]
            }).collect();
            frame.render_widget(Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title(" CONFIGURATION · Tab selects · type to edit ")), areas[1]);
            let mut activity: Vec<Line> = snapshot.jobs.iter().rev().enumerate().map(|(i,j)| Line::from(format!("{} {}  {}  {}", if i == job_index { "›" } else { " " }, j.id, j.status, j.command))).collect();
            if !app.log.is_empty() { activity.push(Line::from("── OUTPUT ──")); activity.extend(app.log.lines().map(|s| Line::from(s.to_string()))); }
            activity.push(Line::from("── ACTIVITY ──")); activity.extend(snapshot.events.iter().rev().take(30).map(|s| Line::from(s.clone())));
            frame.render_widget(Paragraph::new(activity).scroll((scroll, 0)).wrap(Wrap { trim: false }).block(Block::default().borders(Borders::ALL).title(" JOBS / OUTPUT · ↑↓ select · F8 log · F9 cancel · PgUp/PgDn scroll ")), areas[2]);
            frame.render_widget(Paragraph::new(app.notice.as_str()).wrap(Wrap { trim: true }).block(Block::default().borders(Borders::ALL)), areas[3]);
            frame.render_widget(Paragraph::new(format!("Ctrl-S save · Ctrl-R reload · F5 {} · F6 stop · F7 test/find IDs · F4 start at login: {}\nEsc/Ctrl-C closes this screen; the bot keeps running in the background · Ctrl-U clear field", if app.running() { "restart" } else { "start in background" }, if app.autostart { "on" } else { "off" })), areas[4]);
        }).map_err(|e| e.to_string())?;
        if !event::poll(Duration::from_millis(150)).map_err(|e| e.to_string())? {
            continue;
        }
        match event::read().map_err(|e| e.to_string())? {
            Event::Paste(text) => {
                app.fields[field].extend(text.chars().filter(|c| !c.is_control()))
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                let control = key.modifiers.contains(KeyModifiers::CONTROL);
                match key.code {
                    KeyCode::Esc => break,
                    KeyCode::Char('c') if control => break,
                    KeyCode::Char('s') if control => app.save(),
                    KeyCode::Char('r') if control => app.reload(),
                    KeyCode::Char('u') if control => app.fields[field].clear(),
                    KeyCode::Tab => field = (field + 1) % LABELS.len(),
                    KeyCode::BackTab => field = (field + LABELS.len() - 1) % LABELS.len(),
                    KeyCode::Backspace => {
                        app.fields[field].pop();
                    }
                    KeyCode::Char(c) if !control => app.fields[field].push(c),
                    KeyCode::F(5) => app.start(),
                    KeyCode::F(6) => app.stop(),
                    KeyCode::F(7) => app.test(),
                    KeyCode::F(4) => app.toggle_autostart(),
                    KeyCode::Up => job_index = job_index.saturating_sub(1),
                    KeyCode::Down => {
                        job_index = (job_index + 1).min(snapshot.jobs.len().saturating_sub(1))
                    }
                    KeyCode::PageDown => scroll = scroll.saturating_add(10),
                    KeyCode::PageUp => scroll = scroll.saturating_sub(10),
                    KeyCode::F(8) => {
                        if let Some(job) = snapshot.jobs.iter().rev().nth(job_index) {
                            app.select_job(job.id.clone());
                            scroll = 0;
                        }
                    }
                    KeyCode::F(9) => {
                        if let Some(job) = snapshot.jobs.iter().rev().nth(job_index) {
                            app.cancel(&job.id);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok(())
}
