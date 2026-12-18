//! The bot as a background service: started detached so it outlives the
//! screen or terminal that started it, found again by whichever screen opens
//! next, and controlled through small files beside its configuration.
//!
//! The running service publishes `service.json` (its pid, status, recent
//! activity and jobs); a screen asks it to stop, restart or cancel jobs by
//! writing `stop.request` / `restart.request` / `cancel.request`. No sockets, no signals: the same on
//! every platform, and nothing to clean up when either side dies.

use crate::{
    config,
    runtime::{JobInfo, Snapshot},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub pid: u32,
    pub running: bool,
    pub status: String,
    pub events: VecDeque<String>,
    pub jobs: Vec<JobInfo>,
    /// Unix seconds: when it started and when it last wrote.
    pub started: u64,
    pub at: u64,
    /// The detached process's output, for when it fails before it can say why.
    pub log: Option<PathBuf>,
    /// The last restart this service carried out, as the one who asked
    /// named it: how they tell it is done.
    pub restarted: String,
}

impl State {
    /// Running, and its process still exists: a crash leaves `running` true
    /// in the file, so the pid is what decides.
    pub fn alive(&self) -> bool {
        self.running && self.pid != 0 && kaos_core::processes::pid_alive(self.pid)
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            running: self.alive(),
            status: self.status.clone(),
            events: self.events.clone(),
            jobs: self.jobs.clone(),
            working: false,
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn file(name: &str) -> Result<PathBuf, String> {
    Ok(config::directory()?.join(name))
}

pub fn read() -> Option<State> {
    let text = std::fs::read(file("service.json").ok()?).ok()?;
    serde_json::from_slice(&text).ok()
}

/// Set on the image a restart runs, to the restart's name.
pub const RESTARTED_ENV: &str = "KAOS_TELEGRAM_RESTARTED";

/// The background service, when one is running.
pub fn running() -> Option<State> {
    read().filter(State::alive)
}

/// Start `kaos telegram run` detached: its own session, so closing the
/// terminal or window that started it does not end it. It also appears in
/// `kaos processes` like any detached run.
pub fn start(workspace: &Path) -> Result<State, String> {
    if let Some(state) = running() {
        return Ok(state);
    }
    let dir = config::directory()?;
    config::private_dir(&dir)?;
    for stale in ["stop.request", "restart.request", "cancel.request"] {
        let _ = std::fs::remove_file(dir.join(stale));
    }
    let exe = crate::runtime::executable()?;
    let cwd = if workspace.is_dir() {
        workspace.to_path_buf()
    } else {
        dir.clone()
    };
    let record = kaos_core::processes::spawn_detached(
        &exe,
        &["telegram".into(), "run".into()],
        &cwd,
        "Telegram bot (Abraxas)",
        &[],
    )?;
    let state = State {
        pid: record.pid,
        running: true,
        status: "Starting in the background…".into(),
        started: now(),
        at: now(),
        log: Some(record.log()),
        ..State::default()
    };
    // The service overwrites this as soon as it connects; until then the
    // screens can already see, and stop, what they started.
    write(&state)?;
    Ok(state)
}

/// Ask the background service to stop; it finishes its turn and jobs first.
pub fn stop() -> Result<bool, String> {
    if running().is_none() {
        return Ok(false);
    }
    config::private_write(&file("stop.request")?, b"stop")?;
    Ok(true)
}

/// Ask the background service to restart itself: it stops its turn and bot
/// jobs, then runs again from the binary on disk with the saved settings.
///
/// The service does it, not the one asking, so a restart asked from inside
/// one of its own turns — Abraxas running `kaos telegram restart` — still
/// happens when that turn is stopped by it. `None` when nothing runs.
pub fn restart() -> Result<Option<String>, String> {
    if running().is_none() {
        return Ok(None);
    }
    let name = format!("{}-{}", std::process::id(), kaos_universe::stamp());
    config::private_write(&file("restart.request")?, name.as_bytes())?;
    Ok(Some(name))
}

/// Wait up to `limit` for the service to have carried out restart `name`.
pub fn wait_restarted(name: &str, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if read().is_some_and(|state| state.restarted == name && state.alive()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Wait up to `limit` for the service to be gone.
pub fn wait_stopped(limit: Duration) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if running().is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    running().is_none()
}

/// Ask the background service to cancel a bot job (or `all`).
pub fn cancel(id: &str) -> Result<(), String> {
    let path = file("cancel.request")?;
    let mut ids = std::fs::read_to_string(&path).unwrap_or_default();
    ids.push_str(id);
    ids.push('\n');
    config::private_write(&path, ids.as_bytes())
}

fn write(state: &State) -> Result<(), String> {
    config::private_write(
        &file("service.json")?,
        &serde_json::to_vec(state).map_err(|e| e.to_string())?,
    )
}

/// The service side: publish what it is doing, and take what screens ask.
pub struct Publisher {
    started: u64,
    last: String,
    written: Instant,
    log: Option<PathBuf>,
    /// The restart this process is, when it is one.
    pub restarted: String,
}

/// What a screen asked of the running service since the last look.
#[derive(Debug, Default, PartialEq)]
pub struct Requests {
    pub stop: bool,
    /// A restart, by the name its asker gave it.
    pub restart: Option<String>,
    pub cancel: Vec<String>,
}

impl Publisher {
    pub fn new() -> Self {
        Self {
            started: now(),
            last: String::new(),
            written: Instant::now() - Duration::from_secs(60),
            // The log `start` recorded, if this process is that service.
            log: read()
                .filter(|s| s.pid == std::process::id())
                .and_then(|s| s.log),
            restarted: std::env::var(RESTARTED_ENV).unwrap_or_default(),
        }
    }

    /// Write the snapshot when it changed, and at least every few seconds so
    /// a screen can tell a quiet service from a stale file.
    pub fn publish(&mut self, snapshot: &Snapshot, running: bool) {
        let state = State {
            pid: std::process::id(),
            running,
            status: snapshot.status.clone(),
            events: snapshot
                .events
                .iter()
                .rev()
                .take(80)
                .rev()
                .cloned()
                .collect(),
            jobs: snapshot.jobs.clone(),
            started: self.started,
            at: now(),
            log: self.log.clone(),
            restarted: self.restarted.clone(),
        };
        let key = serde_json::to_string(&(
            &state.status,
            &state.events,
            &state.jobs,
            running,
            &state.restarted,
        ))
        .unwrap_or_default();
        let due = key != self.last || self.written.elapsed() >= Duration::from_secs(5) || !running;
        if due && write(&state).is_ok() {
            self.last = key;
            self.written = Instant::now();
        }
    }

    pub fn requests(&self) -> Requests {
        let mut requests = Requests::default();
        if let Ok(path) = file("stop.request") {
            requests.stop = std::fs::remove_file(path).is_ok();
        }
        if let Ok(path) = file("restart.request") {
            if let Ok(name) = std::fs::read_to_string(&path) {
                if std::fs::remove_file(&path).is_ok() {
                    requests.restart = Some(name.trim().to_string());
                }
            }
        }
        if let Ok(path) = file("cancel.request") {
            let taking = path.with_extension("taking");
            if std::fs::rename(&path, &taking).is_ok() {
                requests.cancel = std::fs::read_to_string(&taking)
                    .unwrap_or_default()
                    .lines()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(String::from)
                    .collect();
                let _ = std::fs::remove_file(taking);
            }
        }
        requests
    }
}

// ------------------------------------------------------------ new builds

/// What identifies one build of the binary at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Build {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    inode: u64,
}

fn build(path: &Path) -> Option<Build> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Build {
        len: meta.len(),
        modified: meta.modified().ok()?,
        #[cfg(unix)]
        inode: std::os::unix::fs::MetadataExt::ino(&meta),
    })
}

/// Watches the binary the service runs from. A rebuild replaces it on disk
/// while the old image keeps running; once the new file has held still, it
/// is a build to move to.
pub struct Upgrade {
    pub path: PathBuf,
    running: Option<Build>,
    candidate: Option<(Build, Instant)>,
    checked: Instant,
}

impl Upgrade {
    pub fn new() -> Result<Self, String> {
        Ok(Self::at(crate::runtime::executable()?))
    }

    fn at(path: PathBuf) -> Self {
        Self {
            running: build(&path),
            path,
            candidate: None,
            checked: Instant::now(),
        }
    }

    /// A different build has been at the path, unchanged, for a few seconds.
    pub fn ready(&mut self) -> bool {
        if self.checked.elapsed() < Duration::from_secs(2) {
            return false;
        }
        self.checked = Instant::now();
        let Some(now) = build(&self.path) else {
            // Mid-replace: the path is briefly missing.
            self.candidate = None;
            return false;
        };
        if Some(now) == self.running {
            self.candidate = None;
            return false;
        }
        match self.candidate {
            Some((seen, since)) if seen == now => since.elapsed() >= Duration::from_secs(4),
            _ => {
                self.candidate = Some((now, Instant::now()));
                false
            }
        }
    }

    /// Do not try this build again (it failed its check).
    pub fn skip(&mut self) {
        self.running = build(&self.path);
        self.candidate = None;
    }

    /// The new build can run the bot: it was built with Telegram and answers
    /// with this very configuration. A build without the feature, or one
    /// that does not start, is left alone.
    pub fn check(&self) -> Result<(), String> {
        let expected = config::path()?;
        let mut child = std::process::Command::new(&self.path)
            .args(["telegram", "path"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("the new build does not start: {e}"))?;
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => {
                    let mut out = String::new();
                    if let Some(mut stdout) = child.stdout.take() {
                        let _ = std::io::Read::read_to_string(&mut stdout, &mut out);
                    }
                    return if status.success() && out.trim() == expected.to_string_lossy() {
                        Ok(())
                    } else {
                        Err("the new build has no Telegram support (build with --features telegram)".into())
                    };
                }
                None if Instant::now() > until => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("the new build did not answer within 20s".into());
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// Become the new build: the same process, the same pid, so screens and
    /// `kaos processes` keep following it. `note` tells the new image why it
    /// started. Returns only if that fails.
    pub fn become_new(&self, note: (&str, &str)) -> String {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let error = std::process::Command::new(&self.path)
                .args(["telegram", "run"])
                .env(note.0, note.1)
                .exec();
            format!("could not switch to the new build: {error}")
        }
        #[cfg(not(unix))]
        {
            // No exec: start the new build detached and let this one end.
            match kaos_core::processes::spawn_detached(
                &self.path,
                &["telegram".into(), "run".into()],
                &std::env::current_dir().unwrap_or_default(),
                "Telegram bot (Abraxas)",
                &[(note.0.into(), note.1.into())],
            ) {
                Ok(_) => std::process::exit(0),
                Err(error) => format!("could not start the new build: {error}"),
            }
        }
    }
}

// ------------------------------------------------------------ at login

/// Where the login hook lives: an XDG autostart entry on Linux desktops, a
/// LaunchAgent on macOS. Files only — nothing is registered with a system
/// tool, and removing the file undoes it.
fn autostart_path() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is required")?;
    if cfg!(target_os = "macos") {
        Ok(home.join("Library/LaunchAgents/com.kaos.kaos-telegram.plist"))
    } else {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        Ok(config.join("autostart/kaos-telegram.desktop"))
    }
}

pub fn autostart() -> bool {
    autostart_path().is_ok_and(|path| path.exists())
}

fn quote(text: &str) -> String {
    format!(
        "\"{}\"",
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('`', "\\`")
            .replace('$', "\\$")
    )
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Start the bot in the background whenever the person logs in.
pub fn set_autostart(on: bool) -> Result<String, String> {
    let path = autostart_path()?;
    if !on {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok("The bot no longer starts at login.".into()),
        };
    }
    let exe = crate::runtime::executable()?;
    let exe = exe.to_string_lossy();
    let text = if cfg!(target_os = "macos") {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>com.kaos.kaos-telegram</string>\n<key>ProgramArguments</key><array><string>{}</string><string>telegram</string><string>start</string></array>\n<key>RunAtLoad</key><true/>\n</dict></plist>\n",
            xml(&exe)
        )
    } else {
        format!(
            "[Desktop Entry]\nType=Application\nName=Abraxas on Telegram\nComment=Kaos Telegram bot in the background\nExec={} telegram start\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
            quote(&exe)
        )
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(format!(
        "The bot starts in the background at login ({}).",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crashed_service_is_not_running_and_requests_are_taken_once() {
        let mut state = State {
            pid: std::process::id(),
            running: true,
            ..State::default()
        };
        assert!(state.alive());
        state.pid = u32::MAX - 1;
        assert!(!state.alive(), "a pid that is gone is not a running bot");
        state.pid = std::process::id();
        state.running = false;
        assert!(!state.alive(), "a clean stop says so");
        assert_eq!(quote("/a b/kaos$x"), "\"/a b/kaos\\$x\"");
    }

    #[test]
    fn a_rebuild_is_taken_only_once_it_holds_still() {
        let dir =
            std::env::temp_dir().join(format!("kaos-telegram-upgrade-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("kaos");
        std::fs::write(&path, "old build").unwrap();
        let mut watch = Upgrade::at(path.clone());
        let tick = |watch: &mut Upgrade| {
            watch.checked = Instant::now() - Duration::from_secs(3);
            watch.ready()
        };
        assert!(!tick(&mut watch), "the build it runs is not new");
        // As cargo does it: a new file renamed over the old one.
        std::fs::write(dir.join("kaos.tmp"), "new build, longer").unwrap();
        std::fs::rename(dir.join("kaos.tmp"), &path).unwrap();
        assert!(!tick(&mut watch), "just written: wait for it to hold still");
        watch.candidate.as_mut().unwrap().1 -= Duration::from_secs(5);
        assert!(tick(&mut watch), "held still: ready");
        watch.skip();
        assert!(!tick(&mut watch), "a skipped build is not offered again");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
