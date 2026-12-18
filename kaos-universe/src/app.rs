//! The open Kaos window, reachable from outside it.
//!
//! Abraxas works in a worker process with a shell, not inside the window, so
//! "Abraxas controls the app" needs a channel a shell command can use. This is
//! it: every window keeps a directory under the process registry holding
//!
//! - `state.json` — what the window is showing and set to, rewritten every
//!   couple of seconds while it runs, so an agent can look before it acts;
//! - `inbox.jsonl` — commands for the window, one JSON object per line,
//!   appended by [`send`] and carried out by the window on its next frame;
//! - `done.jsonl` — what became of each command, by its id, so the sender can
//!   wait for the window's own answer rather than assume.
//!
//! `kaos app …` is the shell face of it. Its raw transport is forward-compatible
//! and its structured operation endpoint calls the same engine as the window's
//! agents, runs, tabs, settings, Gods and Universe. That parity also preserves
//! the window's confirmation, launch-review and rite-approval boundaries.

pub use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Parse one app command without making callers depend on the transport's
/// JSON implementation. This keeps the plain, no-default-features binary
/// able to drive a window while the Universe remains the owner of the wire.
pub fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| error.to_string())
}

/// Names the window a process should drive, when it knows (Abraxas's worker
/// is told the window that started it).
pub const WINDOW_ENV: &str = "KAOS_APP_WINDOW";

/// Where every window's directory is kept.
#[must_use]
pub fn root() -> PathBuf {
    kaos_core::processes::root().join("app")
}

/// One window's directory.
#[must_use]
pub fn dir_of(pid: u32) -> PathBuf {
    root().join(pid.to_string())
}

/// The window a command goes to: the one named by [`WINDOW_ENV`], else the
/// most recently active live window.
#[must_use]
pub fn target() -> Option<PathBuf> {
    target_in(&root())
}

fn target_in(root: &Path) -> Option<PathBuf> {
    if let Some(named) = std::env::var(WINDOW_ENV)
        .ok()
        .and_then(|pid| pid.trim().parse::<u32>().ok())
    {
        let dir = root.join(named.to_string());
        if kaos_core::processes::pid_alive(named) && dir.is_dir() {
            return Some(dir);
        }
    }
    let entries = std::fs::read_dir(root).ok()?;
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse::<u32>().ok()?;
            if !kaos_core::processes::pid_alive(pid) {
                return None;
            }
            let path = entry.path();
            let modified = path
                .join("state.json")
                .metadata()
                .and_then(|metadata| metadata.modified())
                .or_else(|_| path.metadata().and_then(|metadata| metadata.modified()))
                .ok()?;
            Some((modified, entry.path()))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, dir)| dir)
}

/// What the window says about itself, or why that cannot be read.
///
/// # Errors
///
/// When no window is open, or its state cannot be read.
pub fn state() -> Result<Value, String> {
    state_in(&root())
}

fn state_in(root: &Path) -> Result<Value, String> {
    let dir = target_in(root).ok_or("no Kaos window is open")?;
    let path = dir.join("state.json");
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        match std::fs::read_to_string(&path) {
            Ok(text) => return serde_json::from_str(&text).map_err(|error| error.to_string()),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(format!("the window has not said its state yet: {error}")),
        }
    }
}

/// Hand the window a command and wait up to `wait` for its answer. The
/// command is an object with at least `"do"`; an `"id"` is added.
///
/// # Errors
///
/// When no window is open, the inbox cannot be written, the window answers
/// with an error, or it does not answer in time.
pub fn send(command: Value, wait: Duration) -> Result<String, String> {
    send_in(&root(), command, wait)
}

fn send_in(root: &Path, command: Value, wait: Duration) -> Result<String, String> {
    let dir = target_in(root).ok_or("no Kaos window is open")?;
    send_to(dir, command, wait)
}

/// A chat must never fall back to driving another window if its parent exits.
pub(crate) fn attached_window() -> Option<PathBuf> {
    let pid = std::env::var(WINDOW_ENV).ok()?.parse::<u32>().ok()?;
    let dir = dir_of(pid);
    (kaos_core::processes::pid_alive(pid) && dir.is_dir()).then_some(dir)
}

fn chat_request(request: &str, plugins: bool) -> Result<Value, String> {
    let mut command = parse(request)?;
    if command.get("op").is_some() {
        if command.get("do").is_some() {
            return Err("choose one command or one operation".into());
        }
        command = json!({"do":"call","operation":command});
    }
    let verb = command["do"]
        .as_str()
        .ok_or("expected a JSON object with do or op")?;
    let payload = if verb == "call" {
        &command["operation"]
    } else {
        &command
    };
    let field = |key: &str| payload[key].as_str().unwrap_or_default().trim();
    if verb == "ask" || (verb == "call" && field("op") == "abraxas.message") {
        return Err("Abraxas cannot message itself through the window".into());
    }
    if let Some(action) = field("op").strip_prefix("plugin.") {
        if !plugins || !matches!(
            action,
            "list" | "source" | "settings" | "check" | "try" | "install" | "update"
                | "enable" | "disable" | "run" | "configure"
        ) {
            return Err("this plugin operation is unavailable to Abraxas".into());
        }
    }
    if field("op") == "run.permission"
        || (field("op") == "multiverse.control" && field("action") == "auto_accept")
        || ((verb == "set" || field("op") == "settings.set")
            && matches!(field("key"), "KAOS_FULL_MACHINE_ACCESS" | "KAOS_ALLOW_SUDO"))
    {
        return Err("this permission decision needs the user in the window".into());
    }
    Ok(command)
}

pub(crate) fn chat_control(request: &str) -> Result<String, String> {
    send_chat_request(request, false)
}

/// Only an authorized local working turn can manage plugins in its own window.
pub(crate) fn chat_control_with_plugins(request: &str) -> Result<String, String> {
    send_chat_request(request, true)
}

fn send_chat_request(request: &str, plugins: bool) -> Result<String, String> {
    let dir = attached_window().ok_or("the original Kaos window closed")?;
    let command = chat_request(request, plugins)?;
    let reply = send_to(dir, command, Duration::from_secs(10))?;
    if reply.len() > 16384 {
        return Ok(format!(
            "{}… [truncated; narrow the request]",
            &reply[..reply.floor_char_boundary(16000)]
        ));
    }
    Ok(reply)
}

fn send_to(dir: PathBuf, mut command: Value, wait: Duration) -> Result<String, String> {
    let id = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    command["id"] = json!(id);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("inbox.jsonl"))
        .map_err(|error| format!("could not reach the window: {error}"))?;
    writeln!(file, "{command}").map_err(|error| error.to_string())?;
    drop(file);
    let began = Instant::now();
    while began.elapsed() < wait {
        if let Some(answer) = answer(&dir, &id) {
            return if answer["ok"].as_bool().unwrap_or(false) {
                Ok(answer["said"].as_str().unwrap_or("done").to_string())
            } else {
                Err(answer["said"].as_str().unwrap_or("refused").to_string())
            };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(
        "the window did not answer in time (it may be busy or minimised); the command stays queued"
            .into(),
    )
}

fn answer(dir: &Path, id: &str) -> Option<Value> {
    let text = std::fs::read_to_string(dir.join("done.jsonl")).ok()?;
    text.lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|value| value["id"].as_str() == Some(id))
}

/// The window's side: its directory, and how far into its inbox it has read.
pub struct Window {
    dir: PathBuf,
    read: u64,
    said: Instant,
    /// The state writer: the window hands it the newest state and never
    /// waits on the disk itself.
    writer: std::sync::mpsc::Sender<String>,
}

impl Window {
    /// Make this process's window directory, starting past anything already
    /// in an inbox of the same pid (a stale one from a reused pid).
    #[must_use]
    pub fn open() -> Self {
        Self::open_in(&root())
    }

    fn open_in(root: &Path) -> Self {
        let dir = root.join(std::process::id().to_string());
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::remove_file(dir.join("inbox.jsonl"));
        let _ = std::fs::remove_file(dir.join("done.jsonl"));
        // The state file is rewritten every couple of seconds, and a rename on
        // a busy disk once held the window's own thread for fifteen seconds —
        // long enough for the desktop to offer to kill the app. So it is
        // written here, on its own thread; only the newest state waiting is
        // written, and the window only ever hands it over.
        let (writer, states) = std::sync::mpsc::channel::<String>();
        let path = dir.join("state.json");
        let _ = std::thread::Builder::new()
            .name("app-state".into())
            .spawn(move || {
                while let Ok(mut state) = states.recv() {
                    while let Ok(newer) = states.try_recv() {
                        state = newer;
                    }
                    let aside = path.with_extension("new");
                    if std::fs::write(&aside, state).is_ok() {
                        let _ = std::fs::rename(aside, &path);
                    }
                }
            });
        Self {
            dir,
            read: 0,
            said: Instant::now() - Duration::from_secs(60),
            writer,
        }
    }

    /// Commands that arrived since the last call.
    pub fn take(&mut self) -> Vec<Value> {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut file) = std::fs::File::open(self.dir.join("inbox.jsonl")) else {
            return Vec::new();
        };
        if file.metadata().map_or(0, |m| m.len()) <= self.read {
            return Vec::new();
        }
        let mut text = String::new();
        if file.seek(SeekFrom::Start(self.read)).is_err() || file.read_to_string(&mut text).is_err()
        {
            return Vec::new();
        }
        // Only whole lines: a writer may be half way through the next one.
        let whole = text.rfind('\n').map_or(0, |end| end + 1);
        self.read += whole as u64;
        text[..whole]
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// Say what became of a command.
    pub fn answer(&self, command: &Value, result: &Result<String, String>) {
        let (ok, said) = match result {
            Ok(said) => (true, said.as_str()),
            Err(said) => (false, said.as_str()),
        };
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("done.jsonl"))
        {
            let _ = writeln!(
                file,
                "{}",
                json!({"id": command["id"], "ok": ok, "said": said})
            );
        }
    }

    /// Whether the state is due to be said again.
    #[must_use]
    pub fn state_due(&self) -> bool {
        self.said.elapsed() >= Duration::from_secs(2)
    }

    /// Say the window's state.
    pub fn say_state(&mut self, state: &Value) {
        self.said = Instant::now();
        let _ = self.writer.send(state.to_string());
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_authoring_never_delegates_review_or_delivery() {
        for op in ["plugin.approve", "plugin.reject", "plugin.deliver", "plugin.future"] {
            let request = json!({"do":"call", "operation":{"op":op}});
            assert!(chat_request(&request.to_string(), true).is_err());
        }
        let request = r#"{"op":"plugin.install","source":"..."}"#;
        assert!(chat_request(request, false).is_err());
        assert_eq!(chat_request(request, true).unwrap()["operation"]["op"], "plugin.install");
    }

    #[test]
    fn chat_controls_cannot_self_approve_or_requeue() {
        for command in [
            json!(null),
            json!([]),
            json!({"do":"ask","message":"again"}),
            json!({"op":"abraxas.message"}),
            json!({"do":"call","operation":{"op":"run.permission","decision":"allow-once"}}),
            json!({"op":"multiverse.control","action":"auto_accept","on":true}),
            json!({"op":"settings.set","key":" KAOS_ALLOW_SUDO ","value":"1"}),
            json!({"do":"set","key":"KAOS_FULL_MACHINE_ACCESS","value":"1"}),
            json!({"do":"api","op":"tab.close"}),
        ] {
            assert!(chat_request(&command.to_string(), false).is_err(), "{command}");
        }
        let op = json!({"op":"tab.open","kind":"source"});
        assert_eq!(
            chat_request(&op.to_string(), false).unwrap(),
            json!({"do":"call","operation":op})
        );
    }

    /// A command written by one side is read by the other exactly once, and
    /// its answer finds its way back by id.
    #[test]
    fn a_command_goes_in_once_and_its_answer_comes_back() {
        let scratch = std::env::temp_dir().join(format!("kaos-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        let mut window = Window::open_in(&scratch);
        window.say_state(&json!({"active": "home"}));
        assert_eq!(state_in(&scratch).unwrap()["active"], "home");
        let root = scratch.clone();
        let sender = std::thread::spawn(move || {
            send_in(
                &root,
                json!({"do": "open", "place": "runs"}),
                Duration::from_secs(5),
            )
        });
        let mut got = Vec::new();
        for _ in 0..100 {
            got = window.take();
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["place"], "runs");
        assert!(window.take().is_empty(), "read once");
        window.answer(&got[0], &Ok("opened Runs".into()));
        assert_eq!(sender.join().unwrap().unwrap(), "opened Runs");
        drop(window);
        let _ = std::fs::remove_dir_all(scratch);
    }
}
