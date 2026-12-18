//! Starting the browser, and — the part that actually matters — stopping it.
//!
//! # Chromium does not exit
//!
//! `--dump-dom` prints the rendered document and then keeps running. Measured,
//! not assumed: two runs against a trivial page produced the whole document and
//! then sat there until they were killed. So a caller that spawns Chromium and
//! waits for it hangs forever, on every page, including the ones that worked.
//!
//! Every launch here is therefore bounded by the host and killed by the host.
//! The deadline is not a safety net for pathological pages; it is the ordinary
//! way a fetch ends.
//!
//! # Chromium is also loud
//!
//! A bare launch writes its updater's chatter into the same stream as the
//! document — again measured: a first attempt returned the page buried under a
//! hundred lines of version and disk-space logging. [`QUIET`] is the set of
//! flags that stops it. They are not polish. Without them the output is not
//! parseable, and the parser would be written against noise.

use std::process::{Command, Stdio};
use std::time::Duration;

use crate::visibility::Visibility;

/// Flags that keep a launch quiet, private, and uninterested in the network
/// beyond the page it was asked for.
///
/// Each one earns its place:
///
/// - the first-run and default-browser checks would otherwise block on a dialog
///   that no one is looking at;
/// - background networking, component updates and sync are Chrome talking to
///   Google about itself, which a page fetch has no business doing and which
///   was observed writing into the captured stream;
/// - extensions and metrics are state we promised not to carry between runs;
/// - `--log-level=3` is errors only, which is what makes stdout the document.
pub const QUIET: &[&str] = &[
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    "--disable-extensions",
    "--disable-client-side-phishing-detection",
    "--metrics-recording-only",
    "--log-level=3",
];

/// How long a page is given to render before the browser is killed.
///
/// Generous next to an HTTP fetch and still short next to a person's patience.
/// A page that has not settled in this long is one whose scripts are waiting on
/// something that is not coming.
pub const RENDER_TIMEOUT: Duration = Duration::from_secs(30);

/// How much virtual time Chromium is told to advance before it dumps.
///
/// This is what makes a rendered fetch deterministic. Rather than sleeping and
/// hoping the page settled, Chromium fast-forwards its own clock through the
/// timers and deferred work, then dumps. Two fetches of the same page produce
/// the same document, which a wall-clock sleep cannot promise.
///
/// Ignored when a window is open: fast-forwarding time under someone who is
/// watching produces a page that flickers through its own loading states and
/// then sits there, which is worse to look at than simply letting it load.
pub const VIRTUAL_TIME_BUDGET_MS: u64 = 5_000;

/// One browser launch, fully specified.
#[derive(Clone, Debug)]
pub struct Launch {
    /// The provisioned executable. Never a system browser — see
    /// [`crate::chromium`].
    pub binary: std::path::PathBuf,
    /// A profile directory that starts empty and is removed afterwards.
    pub profile: std::path::PathBuf,
    /// Whether a window opens.
    pub visibility: Visibility,
    /// How long before the browser is killed.
    pub timeout: Duration,
}

impl Launch {
    /// A headless launch with the standard deadline.
    #[must_use]
    pub fn new(
        binary: impl Into<std::path::PathBuf>,
        profile: impl Into<std::path::PathBuf>,
    ) -> Self {
        Self {
            binary: binary.into(),
            profile: profile.into(),
            visibility: Visibility::Headless,
            timeout: RENDER_TIMEOUT,
        }
    }

    /// The same launch, watched.
    #[must_use]
    pub fn watching(mut self, visibility: Visibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// Every argument, in order, for rendering one page.
    ///
    /// Assembled in one place so the flags a person watches with and the flags
    /// a headless fetch uses are demonstrably the same list plus or minus the
    /// window — otherwise "watch it work" would be watching a different browser
    /// than the one that does the work.
    #[must_use]
    pub fn args(&self, url: &str) -> Vec<String> {
        let mut args: Vec<String> = Vec::new();
        args.extend(
            self.visibility
                .flags()
                .iter()
                .map(|flag| (*flag).to_string()),
        );
        args.push("--disable-gpu".to_string());
        args.extend(QUIET.iter().map(|flag| (*flag).to_string()));
        args.push(format!("--user-data-dir={}", self.profile.display()));
        // Only when nobody is looking: see VIRTUAL_TIME_BUDGET_MS.
        if !self.visibility.visible() {
            args.push(format!("--virtual-time-budget={VIRTUAL_TIME_BUDGET_MS}"));
        }
        args.push("--dump-dom".to_string());
        args.push(url.to_string());
        args
    }

    /// Spawn the browser for one page and answer with the rendered document.
    ///
    /// The child is killed when the deadline passes OR as soon as it has
    /// finished writing, whichever comes first — see the module note: it does
    /// not exit on its own, so "finished writing" is the normal ending and the
    /// deadline is the backstop.
    ///
    /// # Errors
    ///
    /// When the browser cannot be started, or produced nothing before its
    /// deadline.
    pub fn render(&self, url: &str) -> Result<String, String> {
        use std::io::Read;
        use std::sync::mpsc::{self, RecvTimeoutError};
        use std::time::Instant;

        let mut child = Command::new(&self.binary)
            .args(self.args(url))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("could not start the browser: {error}"))?;

        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err("the browser gave no output stream".to_string());
        };

        // Read on another thread and decide on this one. Reading to the end
        // here would block for the whole deadline on EVERY page, because the
        // browser does not close its output when it has finished writing — it
        // simply stops. Waiting for the stream to end is therefore waiting for
        // the kill, which would make every rendered page cost the full timeout.
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            while let Ok(read) = stdout.read(&mut buffer) {
                if read == 0 || sender.send(buffer[..read].to_vec()).is_err() {
                    break;
                }
            }
        });

        let deadline = Instant::now() + self.timeout;
        let mut document = String::new();
        let mut last_byte_at = Instant::now();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match receiver.recv_timeout(left.min(POLL)) {
                Ok(chunk) => {
                    document.push_str(&String::from_utf8_lossy(&chunk));
                    last_byte_at = Instant::now();
                    // A closing tag is the document, whole. Stop immediately
                    // rather than waiting to be killed.
                    if document.contains("</html>") {
                        break;
                    }
                }
                // Nothing arrived. A page that has written something and then
                // gone quiet has finished — some documents have no `</html>`
                // at all, and waiting out the deadline for them would be the
                // same bug in a smaller costume.
                Err(RecvTimeoutError::Timeout) => {
                    if !document.trim().is_empty() && last_byte_at.elapsed() >= SETTLE {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }

        // Whatever happened, this process does not outlive the call.
        stop(child.id());
        let _ = child.kill();
        let _ = child.wait();

        if document.trim().is_empty() {
            return Err(format!("the browser rendered nothing for {url}"));
        }
        Ok(document)
    }
}

/// How often to look up from waiting and check the deadline.
const POLL: Duration = Duration::from_millis(100);

/// How long a browser must be silent before its output counts as finished.
///
/// Long enough that a slow chunk boundary is not mistaken for the end, short
/// enough that a page with no `</html>` does not cost the whole deadline.
const SETTLE: Duration = Duration::from_millis(600);

/// Stop a process by id, without waiting on it.
///
/// Public because [`crate::browser`] holds a browser open across many actions
/// and must be able to end it from its own teardown.
///
/// Used by the deadline thread, which has no handle to the child — only its id.
/// A failure is ignored on purpose: the usual reason is that the browser
/// already finished, which is the outcome this was trying to produce.
pub fn stop(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .arg("-KILL")
            .arg("--")
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn launch() -> Launch {
        Launch::new(PathBuf::from("/nowhere/chrome"), PathBuf::from("/tmp/p"))
    }

    /// The one difference between watching and not watching is the window.
    /// If the two argument lists diverged anywhere else, a person would be
    /// auditing a browser that is not the one doing the work.
    #[test]
    fn watching_changes_the_window_and_almost_nothing_else() {
        let headless = launch().args("https://example.com");
        let visible = launch()
            .watching(Visibility::Visible)
            .args("https://example.com");

        assert!(headless.contains(&"--headless=new".to_string()));
        assert!(!visible.contains(&"--headless=new".to_string()));

        // Every quieting flag applies to both, or the watched run would be
        // noisier than the one it stands in for.
        for flag in QUIET {
            assert!(
                headless.contains(&(*flag).to_string()),
                "headless lost {flag}"
            );
            assert!(
                visible.contains(&(*flag).to_string()),
                "visible lost {flag}"
            );
        }
        // Both end at the same place.
        assert_eq!(headless.last(), Some(&"https://example.com".to_string()));
        assert_eq!(visible.last(), Some(&"https://example.com".to_string()));
    }

    /// Virtual time is for nobody watching. Fast-forwarding under a person
    /// produces a window that flickers through its loading states.
    #[test]
    fn virtual_time_is_only_used_when_no_one_is_looking() {
        let headless = launch().args("https://example.com");
        let visible = launch()
            .watching(Visibility::Visible)
            .args("https://example.com");
        assert!(headless
            .iter()
            .any(|arg| arg.starts_with("--virtual-time-budget=")));
        assert!(!visible
            .iter()
            .any(|arg| arg.starts_with("--virtual-time-budget=")));
    }

    /// The profile is always named, or Chromium would fall back to the real
    /// one — which is the whole thing [`crate::chromium`] exists to prevent.
    #[test]
    fn a_launch_always_names_its_own_profile() {
        for stance in [Visibility::Headless, Visibility::Visible] {
            let args = launch().watching(stance).args("https://example.com");
            assert!(
                args.iter().any(|arg| arg == "--user-data-dir=/tmp/p"),
                "{stance:?} did not pin its profile"
            );
        }
    }

    /// The flags that were measured to matter are actually present.
    #[test]
    fn the_noise_suppressing_flags_are_the_ones_that_were_needed() {
        assert!(QUIET.contains(&"--disable-component-update"));
        assert!(QUIET.contains(&"--disable-background-networking"));
        assert!(QUIET.contains(&"--log-level=3"));
    }

    /// A browser that cannot be started is an error, not a hang.
    #[test]
    fn a_missing_browser_fails_instead_of_blocking() {
        let error = launch().render("https://example.com").unwrap_err();
        assert!(error.contains("could not start the browser"), "{error}");
    }
}
