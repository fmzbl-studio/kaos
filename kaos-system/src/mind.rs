//! Talking to a model, behind one seam.
//!
//! The surfaces never learn what a provider is, and neither does the model
//! of the system. Everything that needs an answer from a model asks a
//! [`Mind`], and the application decides which one is in use — which is
//! what lets the whole studio be tested without a network and without a
//! key.
//!
//! The real implementation runs the `kaos` binary. That is deliberate
//! rather than lazy: kaos already owns credentials, model selection,
//! sessions, tool authority and the chaos harness, and reimplementing any
//! of that here would be a second thing to keep correct. kaos-system is a studio
//! on top of kaos; the host is the host.

use std::io::{BufRead, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Anything that can answer.
pub trait Mind: Send + Sync {
    fn ask(&self, prompt: &str) -> Result<String, String>;
}

/// The host: `kaos chat`.
pub struct Host {
    /// Where to run it. A system that reads files should read the files of
    /// the project it belongs to.
    pub cwd: std::path::PathBuf,
}

impl Default for Host {
    fn default() -> Self {
        Host {
            cwd: std::env::current_dir().unwrap_or_else(|_| ".".into()),
        }
    }
}

impl Mind for Host {
    fn ask(&self, prompt: &str) -> Result<String, String> {
        self.ask_conversation("", prompt)
    }
}

impl Host {
    /// Ask through Kaos's conversational chaos harness, with the transcript
    /// retained by the surface as context. The system studio does not reproduce the
    /// harness prompt: `kaos_core` owns the data boundary and `kaos chat`
    /// owns composition, models, tools, retries and authority.
    pub fn ask_conversation(&self, history: &str, intent: &str) -> Result<String, String> {
        self.ask_conversation_cancellable(history, intent, Arc::new(AtomicBool::new(false)), |_| {})
    }

    /// Ask Kaos while exposing its fold summaries and allowing the caller to
    /// stop the child. The final answer is extracted from the host protocol,
    /// so terminal markers and progress narration never reach the chat bubble.
    pub fn ask_conversation_cancellable<F>(
        &self,
        history: &str,
        intent: &str,
        cancel: Arc<AtomicBool>,
        progress: F,
    ) -> Result<String, String>
    where
        F: FnMut(String),
    {
        self.ask_conversation_in(history, intent, None, cancel, progress)
    }

    /// Use the shared durable archive and model-aware compression for the
    /// studio as well as terminal and ordinary visual chats.
    pub fn ask_session_cancellable<F>(
        &self,
        session: &kaos_core::sessions::Session,
        intent: &str,
        cancel: Arc<AtomicBool>,
        progress: F,
    ) -> Result<String, String>
    where
        F: FnMut(String),
    {
        let store = kaos_core::sessions::Store::new(crate::Session::dir().join("memory"));
        store.save(session)?;
        self.ask_conversation_in(
            "",
            intent,
            Some((&session.id, store.dir())),
            cancel,
            progress,
        )
    }

    fn ask_conversation_in<F>(
        &self,
        history: &str,
        intent: &str,
        session: Option<(&str, &std::path::Path)>,
        cancel: Arc<AtomicBool>,
        mut progress: F,
    ) -> Result<String, String>
    where
        F: FnMut(String),
    {
        let prompt = kaos_core::chat::DEFAULT_CONTEXT.render_conversation(history, intent);
        let mut command = Command::new("kaos");
        if let Some((id, dir)) = session {
            command.env("KAOS_SESSION", id).env("KAOS_SESSION_DIR", dir);
        }
        let mut child = command
            .arg("chat")
            .arg(prompt)
            .env("KAOS_CHAT_OUTPUT", "1")
            .env("KAOS_CHAT_TRACE", "1")
            .env("KAOS_FOLD", "1")
            .current_dir(&self.cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not reach kaos: {e}"))?;

        enum Event {
            Out(String),
            Err(String),
            OutDone,
            ErrDone,
        }
        let (events_tx, events_rx) = std::sync::mpsc::channel();
        if let Some(stdout) = child.stdout.take() {
            let tx = events_tx.clone();
            std::thread::spawn(move || {
                let reader = std::io::BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    let _ = tx.send(Event::Out(line));
                }
                let _ = tx.send(Event::OutDone);
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let tx = events_tx;
            std::thread::spawn(move || {
                let mut text = String::new();
                let _ = std::io::BufReader::new(stderr).read_to_string(&mut text);
                let _ = tx.send(Event::Err(text));
                let _ = tx.send(Event::ErrDone);
            });
        }

        let mut output = String::new();
        let mut error = String::new();
        let mut status = None;
        let mut out_done = false;
        let mut err_done = false;
        while status.is_none() || !out_done || !err_done {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("interrupted by user".into());
            }
            if status.is_none() {
                status = child.try_wait().map_err(|e| format!("kaos stopped: {e}"))?;
            }
            if let Ok(event) = events_rx.recv_timeout(std::time::Duration::from_millis(80)) {
                match event {
                    Event::Out(line) => {
                        if let Some(activity) = activity_line(&line) {
                            progress(activity);
                        }
                        output.push_str(&line);
                        output.push('\n');
                    }
                    Event::Err(text) => error.push_str(&text),
                    Event::OutDone => out_done = true,
                    Event::ErrDone => err_done = true,
                }
            }
        }
        let status = status.unwrap_or_else(|| child.wait().expect("kaos child status"));
        if !status.success() {
            return Err(kaos_core::chat::clean_chat_reply(&error));
        }
        Ok(kaos_core::chat::extract_chat_reply(&output))
    }
}

fn activity_line(line: &str) -> Option<String> {
    match kaos_core::fold::classify(line) {
        kaos_core::fold::Marker::Open(title) => {
            let title = kaos_core::chat::clean_chat_reply(title);
            (!title.is_empty()).then(|| format!("working · {title}"))
        }
        kaos_core::fold::Marker::Loud(text) => {
            let text = kaos_core::chat::clean_chat_reply(text);
            (!text.is_empty()).then(|| text.to_string())
        }
        kaos_core::fold::Marker::Line(text) => {
            let text = kaos_core::chat::clean_chat_reply(text);
            if text.starts_with("chat ") || text.starts_with("event ") {
                Some(text)
            } else {
                None
            }
        }
        kaos_core::fold::Marker::Close => None,
    }
}

/// A mind that answers from a script, for tests and for a studio opened
/// with nothing configured.
///
/// It is not a stub that returns nothing: it returns a real, parseable
/// reply, so the command path is exercised exactly as it would be with a
/// model on the other end.
pub struct Scripted {
    pub replies: std::sync::Mutex<Vec<String>>,
}

impl Scripted {
    #[must_use]
    pub fn new<I, S>(replies: I) -> Scripted
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut replies: Vec<String> = replies
            .into_iter()
            .map(|r| r.as_ref().to_string())
            .collect();
        replies.reverse();
        Scripted {
            replies: std::sync::Mutex::new(replies),
        }
    }
}

impl Mind for Scripted {
    fn ask(&self, _prompt: &str) -> Result<String, String> {
        self.replies
            .lock()
            .map_err(|_| "scripted mind poisoned".to_string())?
            .pop()
            .ok_or_else(|| "the script ran out".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{edit, System};

    /// The whole path from a model's reply to a named, contracted, priced,
    /// compiling system — without a model, so it runs anywhere.
    ///
    /// This is the test that matters most in the crate: it is the only one
    /// that exercises what a builder actually does end to end, and it would
    /// catch a vocabulary the parser cannot read, an edit that does not
    /// apply, or source the language will not take.
    #[test]
    fn a_reply_becomes_a_system_that_compiles_and_prices() {
        let mind = Scripted::new(
            ["One take, and a second look only where it doubts itself.\n\
             /name Change Reviewer\n\
             /about Reads a change and says whether it is sound.\n\
             /input change: the diff to read\n\
             /expect grounded: every objection quotes the change\n\
             /place source as ask\n\
             /place escalate as review\n\
             /place recorder as tape\n\
             /place out as answer\n\
             /wire ask -> review\n\
             /wire review -> tape\n\
             /wire tape -> answer\n\
             /brief review: Review this change and say whether it is sound."],
        );
        let reply = edit::parse(&mind.ask("build me a reviewer").expect("answered"));
        assert!(reply.prose.starts_with("One take"));

        let mut system = System::default();
        let applied = system.apply_each(reply.edits);
        assert!(applied.refused.is_empty(), "{:?}", applied.refused);

        assert_eq!(system.manifest.name, "Change Reviewer");
        assert_eq!(system.manifest.id, "change-reviewer");
        assert_eq!(system.contract.inputs.len(), 1);
        assert_eq!(system.contract.expectations.len(), 1);

        let built = system.ready().expect("a clean system is ready to run");
        assert_eq!(
            built.price.fires, 2,
            "escalate floors at two; the rest is free"
        );
        assert!(built.is_clean(), "{:?}", built.diagnostics);
    }

    #[test]
    fn a_mind_that_runs_out_says_so_rather_than_hanging() {
        let mind = Scripted::new(Vec::<String>::new());
        assert!(mind.ask("anything").is_err());
    }
}
