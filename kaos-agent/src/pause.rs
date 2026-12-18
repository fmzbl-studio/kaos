//! Cooperative suspension for hosted runs.
//!
//! A model timeout is not necessarily a failed working. When the TUI opts a
//! child into this protocol, retryable model boundaries emit a private control
//! line and stop the child process. The parent retains the live process and can
//! continue it with SIGCONT, at which point the interrupted call is retried from
//! the still-live Rebis interpreter stack.
//!
//! # The pause is self-limiting, because cooperation is not guaranteed
//!
//! Every reason this module stops a run for is transient — a model time limit,
//! a rate limit, a step budget, a `finish` that carried no value. None of them
//! needs a person: each is a boundary the run can simply be continued past.
//! Waiting for the parent to say so was still correct, and it was not enough.
//!
//! A run stopped here and was not resumed for fifty minutes. The parent was
//! alive and had received the marker, but its only resume paths were a human
//! pressing resume and the delivery of an awaited input value — a transient
//! pause matched neither, so it sat in state `T` with nothing scheduled to
//! change that. Nothing else could notice, either: a stopped process has not
//! exited, so a supervisor watching for exits sees a healthy job, and the
//! process registry sees a live pid. An unattended run therefore ended
//! silently, at a boundary designed to be survivable.
//!
//! So a resume is armed BEFORE the stop, by a helper in its own process group
//! that outlives the pause and sends SIGCONT when the grace period is up. A
//! parent that resumes sooner still wins and the late signal is a no-op on an
//! already-running process. The knob is a backstop, not a policy: it decides
//! how long a cooperative parent has to act, not whether the run continues.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Set only on child processes whose parent understands [`PAUSED_MARKER`].
pub const ENABLE_ENV: &str = "KAOS_PAUSE_ON_TRANSIENT";
/// The TUI launches each hosted job as a process-group leader, allowing a manual
/// pause or cancellation to include any model/command descendants.
pub const PROCESS_GROUP_ENV: &str = "KAOS_RUN_PROCESS_GROUP";
/// How long a paused run waits for its parent before continuing itself.
/// `0` restores strictly cooperative pausing, where only the parent may resume.
pub const RESUME_ENV: &str = "KAOS_PAUSE_RESUME_S";
/// Private line protocol from a hosted child to the TUI.
pub const PAUSED_MARKER: &str = "\u{1e}KAOS_PAUSED\u{1f}";

/// Long enough for a person watching the TUI to take the pause themselves,
/// short enough that an unattended run loses a minute rather than a night.
const DEFAULT_RESUME_S: u64 = 15;

#[must_use]
pub fn enabled() -> bool {
    kaos_core::config::enabled(ENABLE_ENV)
}

/// Errors that describe an exhausted allowance or a transient provider state,
/// rather than an invalid program/request. Authentication, malformed input,
/// refusals, and other deterministic failures deliberately remain failures.
#[must_use]
pub fn retryable_model_error(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    [
        "timed out",
        "timeout",
        "deadline",
        "time limit",
        "token budget",
        "cut before any answer",
        // A well-formed request the provider accepted and answered with
        // nothing. `backend::answered` words every wire's empty reply this way
        // precisely so it lands here: it is the textbook transient, and the
        // bounded ladders above were simply never told so.
        "answered nothing",
        "rate limit",
        "too many requests",
        "http 408",
        "http 425",
        "http 429",
        "http 500",
        "http 502",
        "http 503",
        "http 504",
        "temporarily unavailable",
        "service unavailable",
        "overloaded",
        "connection reset",
        "connection refused",
        "connection closed",
        "connection aborted",
        "host unreachable",
        "network unreachable",
        "no route to host",
        "name resolution",
        "dns error",
        "dns lookup",
        "failed to lookup address",
        "temporary failure in name resolution",
        "tls handshake",
        "status line",
        "server disconnected",
        "server closed",
        "upstream connect error",
        "bad gateway",
        "gateway timeout",
        "broken pipe",
        "unexpected eof",
        "transport error",
        "network error",
    ]
    .iter()
    .any(|needle| error.contains(needle))
        || contains_server_status(&error)
        || error.contains("exited with 124")
}

/// Every 5xx response is a server-side condition, including nonstandard proxy
/// statuses such as 520-524. Enumerating a few familiar codes caused a new
/// gateway to turn a recoverable outage into a terminal run.
fn contains_server_status(error: &str) -> bool {
    let words = error
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    words.windows(2).any(|pair| {
        matches!(pair[0], "http" | "status")
            && pair[1]
                .parse::<u16>()
                .is_ok_and(|status| (500..600).contains(&status))
    })
}

/// Decode a pause control line without exposing the marker in a transcript.
#[must_use]
pub fn marker_reason(line: &str) -> Option<&str> {
    line.strip_prefix(PAUSED_MARKER)
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
}

/// How long a pause waits for the parent before it continues itself.
///
/// `None` means strictly cooperative: only the parent may resume. That is the
/// old behaviour and it is still selectable, because a frontend that really does
/// hold every pause open — one asking a person to decide — should be able to say
/// so. It is not the default, since the cost of being wrong is a run that stops
/// forever without anything reporting that it has.
#[must_use]
pub fn grace() -> Option<Duration> {
    match kaos_core::config::setting(RESUME_ENV) {
        None => Some(Duration::from_secs(DEFAULT_RESUME_S)),
        Some(found) => found
            .parse::<u64>()
            .ok()
            .filter(|seconds| *seconds > 0)
            .map(Duration::from_secs),
    }
}

/// Arm the resume before the stop, so nothing has to remember to send it.
///
/// The helper must not share the process group it is going to continue. When
/// [`PROCESS_GROUP_ENV`] is set the stop targets the whole group, so a plain
/// child would be stopped along with everything else and the resume it was
/// spawned to deliver would never be sent — which is the trap in miniature: the
/// original incident left a `kill -STOP` in state `T` beside the run it had
/// stopped. `process_group(0)` puts the helper in a group of its own, outside
/// the blast radius, using nothing but `std`.
#[cfg(unix)]
fn arm_resume(target: &str, after: Duration) {
    use std::os::unix::process::CommandExt;

    let seconds = after.as_secs();
    // `env kill`, not `kill`.
    //
    // `sh` is dash on Debian and Ubuntu, and dash's BUILTIN `kill` does not
    // accept the `--` separator: it answers `kill: Illegal number: -` and exits
    // 2. The separator is not optional here — when `PROCESS_GROUP_ENV` is set
    // the target is `-{pid}`, and without `--` that reads as a signal name — so
    // on every one of those systems the armed resume silently did nothing, and
    // a run that paused with no parent listening stayed in state `T` forever.
    // Silently, because the helper's stderr goes nowhere: the one line that
    // said what was wrong was thrown away.
    //
    // `env` is an external command, so the shell execs it instead of resolving
    // a builtin, and it in turn execs the real `kill` from `PATH` — the same
    // binary `kaos_core::processes` invokes directly and which has always
    // handled `--` correctly. That is why the registry's own pause/resume
    // worked while this one did not.
    let script = format!("sleep {seconds}; env kill -CONT -- {target}");
    let mut helper = Command::new("sh");
    helper
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    helper.process_group(0);
    // A helper that cannot be spawned must not stop the run from pausing: the
    // pause is still correct, it just becomes as cooperative as it always was.
    let _ = helper.spawn();
}

/// Stop the current hosted run at a continuation-safe boundary. Returns once the
/// run is continued — by the parent's SIGCONT, or by the armed resume when the
/// parent does not send one. Outside a cooperative TUI child this is a no-op.
#[must_use]
pub fn current_run(reason: &str) -> bool {
    if !enabled() {
        return false;
    }
    let reason = reason.replace(['\n', '\r', '\t'], " ").trim().to_string();
    println!("{PAUSED_MARKER}{reason}");
    let _ = std::io::stdout().flush();

    #[cfg(unix)]
    {
        let pid = std::process::id();
        let target = if kaos_core::config::enabled(PROCESS_GROUP_ENV) {
            format!("-{pid}")
        } else {
            pid.to_string()
        };
        // Before the stop, never after: afterwards is inside the pause, and
        // there is no "afterwards" until something has already resumed us.
        if let Some(after) = grace() {
            arm_resume(&target, after);
        }
        Command::new("kill")
            .arg("-STOP")
            .arg("--")
            .arg(target)
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    #[cfg(not(unix))]
    false
}

/// Pause only when an error is safe to retry. A successful return means the
/// run was resumed and the caller should retry the same model turn.
#[must_use]
pub fn retry_model_error(error: &str) -> bool {
    // Provider recovery is internal and unbounded. Suspending the child here
    // made both frontends report PAUSED and require a second control plane to
    // wake work whose retry loop was already capable of healing itself.
    retryable_model_error(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every wire and every layer says "answered nothing" about the same
    /// thing, and both classifiers have to agree about it.
    ///
    /// The turn level and the wire level report emptiness independently — a
    /// provider call that came back blank, and a whole harness that finished
    /// with no reply — and they are the same failure with the same remedy.
    /// When the wordings drifted apart, one of them was retried and the other
    /// was presented to the reader as a finished turn with nothing in it.
    #[test]
    fn an_empty_turn_reads_as_retryable_at_every_layer_that_names_it() {
        for said in [
            // `backend::answered`, on the wire.
            "claude: the model answered nothing",
            "ollama: the model answered nothing",
            "openrouter: the model answered nothing",
            // `chat_task`, one layer up, when the whole harness came back empty.
            "the turn answered nothing; it finished without producing a reply",
        ] {
            assert!(
                retryable_model_error(said),
                "{said} would end the turn instead of being asked again"
            );
        }
    }

    #[test]
    fn classifies_limits_and_transient_provider_errors_without_hiding_failures() {
        for error in [
            "charge timed out after 10s",
            "request deadline exceeded",
            "openrouter: HTTP 429",
            "model spent its whole token budget thinking",
            "service temporarily unavailable",
            "ollama http: HTTP 507 insufficient storage",
            "proxy HTTP 524",
            "temporary failure in name resolution",
            "TLS handshake interrupted by peer",
            "Error encountered in the status line",
        ] {
            assert!(retryable_model_error(error), "{error}");
        }
        for error in [
            "OPENAI_API_KEY is not set",
            "openai: HTTP 400: invalid model",
            "provider refusal: safety",
            "bad json in response",
            "num_predict 512 was exhausted",
            "num_ctx 512 is too small",
        ] {
            assert!(!retryable_model_error(error), "{error}");
        }
        assert!(retry_model_error("ollama http: network error"));
    }

    #[test]
    fn pause_marker_round_trips_a_reason() {
        let line = format!("{PAUSED_MARKER}model turn timed out after 30s");
        assert_eq!(marker_reason(&line), Some("model turn timed out after 30s"));
        assert_eq!(marker_reason("ordinary output"), None);
    }

    /// A pause with no armed resume is a run that stops forever when the parent
    /// does not act, and nothing upstream can see it: a stopped process has not
    /// exited, so a supervisor watching for exits reports a healthy job.
    #[test]
    fn a_pause_continues_itself_unless_the_grace_is_explicitly_disabled() {
        // The default has to be a real duration rather than "wait for someone".
        let default = grace().expect("an unset knob must still arm a resume");
        assert_eq!(default, Duration::from_secs(DEFAULT_RESUME_S));
        assert!(default > Duration::ZERO);
    }

    #[cfg(unix)]
    fn state_of(pid: u32) -> String {
        let out = Command::new("ps")
            .arg("-o")
            .arg("state=")
            .arg("-p")
            .arg(pid.to_string())
            .output()
            .expect("ps must run");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// The property the incident needed and did not have: a stopped run comes
    /// back without anyone sending anything.
    ///
    /// Stops a real process and lets only the armed resume continue it, which
    /// also covers the trap that made the original failure permanent — a helper
    /// sharing the group it is meant to continue is stopped along with it and
    /// never delivers.
    #[cfg(unix)]
    #[test]
    fn an_armed_resume_continues_a_stopped_process_with_no_parent_help() {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg("sleep 30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("sh must spawn");
        let pid = child.id();

        arm_resume(&pid.to_string(), Duration::from_secs(1));
        assert!(Command::new("kill")
            .arg("-STOP")
            .arg("--")
            .arg(pid.to_string())
            .status()
            .expect("kill must run")
            .success());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(state_of(pid), "T", "the process must actually be stopped");

        // Nothing else is listening. Only the armed resume can end this.
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(250));
            if state_of(pid) != "T" {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("the pause was never continued: a run would have stopped forever");
    }
}
