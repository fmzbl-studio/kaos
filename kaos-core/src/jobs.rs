//! Reusable streamed child-process supervision for Kaos capabilities.
//!
//! Rebis runs, chat turns, code work, and one-shot rites all need the same
//! mechanics: stdin transport, merged stdout/stderr events, process-group
//! ownership, cancellation, and Unix pause/resume. Keeping that here prevents
//! each UI surface from growing its own subtly different subprocess wrapper.

use std::io::{BufReader, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub enum Event {
    Line(String),
    Done(i32),
}

pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub stdin: Option<String>,
    pub process_group: bool,
}

pub struct Job {
    pub id: u64,
    child: Arc<Mutex<Child>>,
    receiver: Receiver<Event>,
    pending: Arc<AtomicUsize>,
    process_group: bool,
}

impl Job {
    pub fn spawn(id: u64, launch: Launch) -> Result<Self, String> {
        Self::spawn_logged(id, launch, None)
    }

    /// Mirror output on the pipe-reader threads, before publishing it to the
    /// frontend. A slow log filesystem must not block the window's poll.
    pub fn spawn_logged(id: u64, launch: Launch, log: Option<PathBuf>) -> Result<Self, String> {
        let mirror = log.map(|path| Arc::new(Mutex::new(Mirror { path, file: None })));
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.args)
            .current_dir(&launch.cwd)
            .envs(launch.env)
            .stdin(if launch.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        if launch.process_group {
            command.process_group(0);
        }

        let mut child = command
            .spawn()
            .map_err(|error| format!("could not launch {}: {error}", launch.program.display()))?;
        if let (Some(input), Some(mut stdin)) = (launch.stdin, child.stdin.take()) {
            thread::spawn(move || {
                let _ = stdin.write_all(input.as_bytes());
            });
        }
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err("could not capture child stdout".to_string());
        };
        let Some(stderr) = child.stderr.take() else {
            let _ = child.kill();
            return Err("could not capture child stderr".to_string());
        };
        let (sender, receiver) = mpsc::sync_channel(EVENT_QUEUE_CAPACITY);
        // One token per reader, so the waiter can tell when both have finished
        // without joining them — see the settle loop below for why a join is
        // the wrong tool here.
        let reading = Arc::new(());
        let pending = Arc::new(AtomicUsize::new(0));
        spawn_reader(
            stdout,
            sender.clone(),
            Arc::clone(&reading),
            Arc::clone(&pending),
            mirror.clone(),
        );
        spawn_reader(
            stderr,
            sender.clone(),
            Arc::clone(&reading),
            Arc::clone(&pending),
            mirror.clone(),
        );
        let child = Arc::new(Mutex::new(child));
        let child_pid = child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .id();
        let owns_process_group = launch.process_group && cfg!(unix);
        let waiter = Arc::clone(&child);
        let queued = Arc::clone(&pending);
        thread::spawn(move || {
            let code = loop {
                let status = waiter
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .try_wait();
                match status {
                    Ok(Some(status)) => break status.code().unwrap_or(-1),
                    Ok(None) => thread::sleep(Duration::from_millis(30)),
                    Err(_) => break -1,
                }
            };
            if owns_process_group {
                // A successful parent exit is also the end of this attached
                // job. Reap descendants before waiting on their inherited
                // pipes, otherwise a background child can keep the row alive.
                kill_tree(child_pid);
            }
            // Let the pipes settle before announcing the exit. Lines and the
            // exit share one channel across three threads, and `drain` stops at
            // `Done` — so a `Done` that overtakes a still-flushing reader
            // silently truncates the transcript.
            //
            // The wait is bounded and deliberately not a `join`. A killed child
            // can leave a descendant holding the write end of these pipes open
            // (that is exactly what `process_group` exists to prevent), and a
            // join would then block until that stranger exited — a run row that
            // never retires. Settling covers every realistic burst; the deadline
            // covers the pathological case, at the cost of the tail of a
            // transcript nobody is still reading.
            let deadline = std::time::Instant::now() + MAX_SETTLE;
            let mut settle = std::time::Instant::now() + SETTLE;
            while Arc::strong_count(&reading) > 1 {
                let now = std::time::Instant::now();
                if now >= deadline {
                    break;
                }
                // A bounded consumer may need many frames to receive a burst.
                // Give it more grace while it is draining, but never let a
                // descendant or a continuously blocked reader keep the run
                // open forever.
                if queued.load(Ordering::Acquire) > 0 {
                    settle = (now + SETTLE).min(deadline);
                } else if now >= settle {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            let _ = sender.send(Event::Done(code));
        });
        Ok(Self {
            id,
            child,
            receiver,
            pending,
            process_group: owns_process_group,
        })
    }

    pub fn drain(&self) -> Vec<Event> {
        self.drain_limit(EVENT_QUEUE_CAPACITY, DRAIN_BYTES)
    }

    /// Consume a bounded share of a frontend's frame budget. The caller can
    /// rotate among jobs without losing queued lines or overtaking `Done`.
    pub fn drain_limit(&self, max_events: usize, max_bytes: usize) -> Vec<Event> {
        let mut events = Vec::new();
        let mut bytes = 0;
        while events.len() < max_events && bytes < max_bytes {
            let Ok(event) = self.receiver.try_recv() else {
                break;
            };
            if let Event::Line(line) = &event {
                self.pending.fetch_sub(1, Ordering::AcqRel);
                bytes += line.len();
            }
            let done = matches!(event, Event::Done(_));
            events.push(event);
            if done {
                break;
            }
        }
        events
    }

    pub fn signal(&self, signal: &str) -> bool {
        let child = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        signal_pid(child.id(), self.process_group, signal)
    }

    pub fn kill(&self) {
        let mut child = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.process_group {
            kill_tree(child.id());
            let _ = child.kill();
        } else {
            let _ = child.kill();
        }
    }
}

/// Stop a worker and its tool descendants, including tools that lead a separate
/// process group. Detached workers use the same explicit Stop semantics as Job.
pub fn kill_tree(pid: u32) {
    // The group may still contain tools after its leader has exited.
    #[cfg(unix)]
    {
        // Freeze an external worker before discovering its descendants. A
        // worker stopping itself must stay awake until it has stopped tools.
        if pid != std::process::id() {
            let _ = signal_pid(pid, true, "-STOP");
            // Not every worker leads its own group; one that does not would
            // run on between its tools' kill and its own.
            let _ = signal_pid(pid, false, "-STOP");
        }
        let children = descendants(pid);
        for &child in &children {
            let _ = signal_pid(child, false, "-STOP");
        }
        for child in children.into_iter().rev() {
            let _ = signal_pid(child, false, "-KILL");
        }
    }
    let _ = signal_pid(pid, cfg!(unix), "-KILL");
    let _ = signal_pid(pid, false, "-KILL");
}

#[cfg(unix)]
fn descendants(root: u32) -> Vec<u32> {
    let Ok(output) = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let entries: Vec<(u32, u32)> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect();
    let mut parents = vec![root];
    let mut cursor = 0;
    while cursor < parents.len() {
        let parent = parents[cursor];
        for &(pid, ppid) in &entries {
            if ppid == parent && !parents.contains(&pid) {
                parents.push(pid);
            }
        }
        cursor += 1;
    }
    parents.remove(0);
    parents
}

impl Drop for Job {
    fn drop(&mut self) {
        // A completed child ignores this; an abandoned visual tab cannot leave
        // model/tool descendants running invisibly.
        self.kill();
    }
}

/// Silence allowed after exit while waiting for pipe EOF. Backpressured output
/// extends this deadline, so slow consumers retain the complete exit tail.
const SETTLE: Duration = Duration::from_millis(750);
/// Absolute limit for post-exit pipe settling. A descendant that inherits a
/// pipe, or a reader that cannot reach EOF, must not keep a run active forever.
const MAX_SETTLE: Duration = Duration::from_secs(5);
/// Backpressure budget per child. Together with the bounded-line reader this
/// puts a hard ceiling on output waiting between a subprocess and the UI.
const EVENT_QUEUE_CAPACITY: usize = 64;
/// One loud child must yield to input and other agents on every UI poll.
const DRAIN_BYTES: usize = 256 * 1024;

struct Mirror {
    path: PathBuf,
    file: Option<std::fs::File>,
}

fn send_line(
    line: String,
    sender: &SyncSender<Event>,
    pending: &AtomicUsize,
    mirror: Option<&Arc<Mutex<Mirror>>>,
) -> bool {
    // Serialize the file and channel together: stdout/stderr must have the
    // same ordering in the live view and the durable log.
    let mut held = mirror.map(|mirror| {
        mirror
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    });
    if let Some(mirror) = held.as_mut() {
        if mirror.file.is_none() {
            mirror.file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&mirror.path)
                .ok();
        }
        if let Some(file) = &mut mirror.file {
            let _ = writeln!(file, "{line}");
        }
    }
    pending.fetch_add(1, Ordering::AcqRel);
    if sender.send(Event::Line(line)).is_err() {
        pending.fetch_sub(1, Ordering::AcqRel);
        false
    } else {
        true
    }
}

/// Stream one pipe into the shared channel, a line at a time.
///
/// `reading` is a liveness token: this thread holds it until the pipe reaches
/// EOF, and dropping it is what tells the waiter the stream is finished.
fn spawn_reader(
    reader: impl std::io::Read + Send + 'static,
    sender: SyncSender<Event>,
    reading: Arc<()>,
    pending: Arc<AtomicUsize>,
    mirror: Option<Arc<Mutex<Mirror>>>,
) {
    thread::spawn(move || {
        let _reading = reading;
        let mut reader = BufReader::new(reader);
        loop {
            match crate::retained::read_bounded_line(
                &mut reader,
                crate::retained::DEFAULT_MAX_LINE_BYTES,
            ) {
                Ok(Some(line)) => {
                    // The child writes for a terminal: colours, hyperlinks,
                    // carriage returns. Nothing in this editor renders an escape
                    // sequence, so an unstripped line reaches the reader as the
                    // literal digits of its own colour codes. Cleaned once here,
                    // at the only place child output enters, rather than at each
                    // pane that shows it.
                    if !send_line(
                        crate::chat::strip_terminal_escapes(&line),
                        &sender,
                        &pending,
                        mirror.as_ref(),
                    ) {
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    send_line(
                        format!("stream error: {error}"),
                        &sender,
                        &pending,
                        mirror.as_ref(),
                    );
                    break;
                }
            }
        }
    });
}

#[cfg(unix)]
fn signal_pid(pid: u32, group: bool, signal: &str) -> bool {
    let target = if group {
        format!("-{pid}")
    } else {
        pid.to_string()
    };
    Command::new("kill")
        .arg(signal)
        .arg("--")
        .arg(target)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(not(unix))]
fn signal_pid(_pid: u32, _group: bool, _signal: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A launch of `sh -c` in the current directory, with nothing inherited.
    fn shell(script: &str) -> Launch {
        Launch {
            program: PathBuf::from("sh"),
            args: vec!["-c".to_string(), script.to_string()],
            cwd: std::env::current_dir().expect("cwd"),
            env: Vec::new(),
            stdin: None,
            process_group: false,
        }
    }

    /// Collect events until `Done` or the deadline. `drain` is deliberately
    /// non-blocking, so every caller — the UI included — has to poll; this is
    /// that polling loop, with a bound so a hung child fails the test rather
    /// than the suite.
    fn collect(job: &Job, within: Duration) -> (Vec<String>, Option<i32>) {
        let deadline = Instant::now() + within;
        let (mut lines, mut code) = (Vec::new(), None);
        while Instant::now() < deadline {
            for event in job.drain() {
                match event {
                    Event::Line(line) => lines.push(line),
                    Event::Done(status) => code = Some(status),
                }
            }
            if code.is_some() {
                return (lines, code);
            }
            thread::sleep(Duration::from_millis(10));
        }
        (lines, code)
    }

    #[test]
    fn a_childs_colour_codes_never_reach_the_editor() {
        // The child writes for a terminal. This editor has no ANSI renderer, so
        // an unstripped line arrives as the literal digits of its own colours —
        // which is what was appearing in run output and chat replies.
        let job = Job::spawn(
            1,
            shell("printf '  \\033[48;2;250;250;250;38;2;74;124;240m- 1964-1973\\033[0m\\n'"),
        )
        .expect("spawn");
        let (lines, code) = collect(&job, Duration::from_secs(5));

        assert_eq!(code, Some(0));
        assert_eq!(
            lines,
            vec!["  - 1964-1973".to_string()],
            "the text survives with its indentation; the escapes do not"
        );
    }

    #[test]
    fn both_streams_are_merged_and_the_exit_code_is_reported() {
        // stdout and stderr are one stream to the caller by design — a rite's
        // diagnostics belong in the transcript beside its output, in order.
        let job = Job::spawn(1, shell("echo out; echo err 1>&2; exit 3")).expect("spawn");
        let (lines, code) = collect(&job, Duration::from_secs(10));
        assert_eq!(code, Some(3), "the child's exit code reaches the caller");
        assert!(lines.contains(&"out".to_string()), "stdout line: {lines:?}");
        assert!(lines.contains(&"err".to_string()), "stderr line: {lines:?}");
    }

    /// `Done` means the job has said everything it will ever say.
    ///
    /// Lines and the exit reach the caller on one channel from three threads,
    /// and `drain` stops at `Done` — so a `Done` racing a still-flushing reader
    /// truncates the transcript. A child that writes a burst and exits at once
    /// is exactly the shape that loses output, so this asserts every line is
    /// present when the exit arrives.
    #[test]
    fn no_output_is_lost_when_a_child_writes_a_burst_and_exits_immediately() {
        const BURST: usize = 200;
        let job = Job::spawn(
            7,
            shell(&format!(
                "i=0; while [ $i -lt {BURST} ]; do echo out-$i; echo err-$i 1>&2; i=$((i+1)); done"
            )),
        )
        .expect("spawn");
        let (lines, code) = collect(&job, Duration::from_secs(20));
        assert_eq!(code, Some(0));
        for i in 0..BURST {
            assert!(
                lines.contains(&format!("out-{i}")),
                "stdout line out-{i} was dropped before Done ({} of {BURST} arrived)",
                lines.len()
            );
            assert!(
                lines.contains(&format!("err-{i}")),
                "stderr line err-{i} was dropped before Done ({} of {BURST} arrived)",
                lines.len()
            );
        }
    }

    #[test]
    fn stdin_is_delivered_to_the_child() {
        let mut launch = shell("cat");
        launch.stdin = Some("a program on stdin\n".to_string());
        let job = Job::spawn(2, launch).expect("spawn");
        let (lines, code) = collect(&job, Duration::from_secs(10));
        assert_eq!(code, Some(0));
        assert_eq!(lines, vec!["a program on stdin".to_string()]);
    }

    #[test]
    fn one_newline_free_record_is_capped_before_it_reaches_the_event_queue() {
        let mut launch = shell("cat");
        launch.stdin = Some(format!(
            "{}\nnext\n",
            "x".repeat(crate::retained::DEFAULT_MAX_LINE_BYTES * 4)
        ));
        let job = Job::spawn(6, launch).expect("spawn");
        let (lines, code) = collect(&job, Duration::from_secs(10));

        assert_eq!(code, Some(0));
        assert!(lines[0].len() <= crate::retained::DEFAULT_MAX_LINE_BYTES);
        assert!(lines[0].ends_with("[line truncated]"));
        assert_eq!(lines[1], "next");
    }

    #[test]
    fn a_missing_program_is_an_error_and_never_a_panic() {
        let mut launch = shell("true");
        launch.program = PathBuf::from("kaos-no-such-executable");
        let Err(error) = Job::spawn(3, launch) else {
            panic!("a missing program must not launch");
        };
        assert!(
            error.contains("could not launch"),
            "the message names the failure: {error}"
        );
    }

    #[test]
    fn mirrored_stdout_and_stderr_match_the_live_transcript() {
        let path = std::env::temp_dir().join(format!("kaos-job-mirror-{}.log", std::process::id()));
        std::fs::write(&path, "").unwrap();
        let job = Job::spawn_logged(
            45,
            shell("i=0; while [ $i -lt 100 ]; do echo out-$i; echo err-$i >&2; i=$((i+1)); done"),
            Some(path.clone()),
        )
        .unwrap();
        let (lines, code) = collect(&job, Duration::from_secs(10));
        assert_eq!(code, Some(0));
        assert_eq!(lines.len(), 200);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            lines.join("\n") + "\n"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn drain_stops_at_done_and_leaves_nothing_behind() {
        let job = Job::spawn(4, shell("echo one; echo two")).expect("spawn");
        let (lines, code) = collect(&job, Duration::from_secs(10));
        assert_eq!(code, Some(0));
        assert_eq!(lines, vec!["one".to_string(), "two".to_string()]);
        // Everything was retired: a drain after Done yields nothing further.
        assert!(job.drain().is_empty());
    }

    #[test]
    fn slow_consumers_yield_between_batches_without_losing_the_exit_tail() {
        let job = Job::spawn(
            42,
            shell("i=0; while [ $i -lt 1200 ]; do echo $i; i=$((i+1)); done"),
        )
        .unwrap();
        // The process exits before the UI has consumed its buffered output.
        thread::sleep(SETTLE + Duration::from_millis(100));
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut lines = Vec::new();
        loop {
            assert!(Instant::now() < deadline, "output never completed");
            let events = job.drain_limit(17, 128);
            assert!(events.len() <= 17);
            for event in events {
                match event {
                    Event::Line(line) => lines.push(line),
                    Event::Done(code) => {
                        assert_eq!(code, 0);
                        assert_eq!(lines, (0..1200).map(|n| n.to_string()).collect::<Vec<_>>());
                        return;
                    }
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_descendant_with_continuous_output_cannot_keep_done_pending_forever() {
        let mut launch = shell("(while :; do echo ready; sleep 0.01; done) & exit 0");
        launch.process_group = true;
        let job = Job::spawn(43, launch).expect("spawn");

        // The short-lived parent exits, but its descendant keeps producing
        // output on the inherited pipe. A moving-only deadline would wait
        // forever here even though the parent has already returned.
        let started = Instant::now();
        let (lines, code) = collect(&job, MAX_SETTLE + Duration::from_secs(2));

        assert_eq!(code, Some(0));
        assert!(!lines.is_empty());
        assert!(started.elapsed() < MAX_SETTLE + Duration::from_secs(1));
    }

    #[test]
    fn killing_a_job_ends_a_child_that_would_otherwise_run_on() {
        let job = Job::spawn(5, shell("sleep 30")).expect("spawn");
        job.kill();
        let (_, code) = collect(&job, Duration::from_secs(10));
        assert!(
            code.is_some(),
            "a killed child still reports Done, so the UI can retire the row"
        );
    }

    /// The claim in `Drop`'s comment, tested: an abandoned tab must not leave
    /// model or tool descendants running invisibly.
    ///
    /// Without `process_group`, killing `sh` leaves the `sleep` it started
    /// orphaned and running. With it, the whole group goes. This is the
    /// difference between closing a tab and leaking a process tree.
    #[cfg(unix)]
    #[test]
    fn a_process_group_job_takes_its_descendants_with_it() {
        let marker = std::env::temp_dir().join(format!(
            "kaos-visual-group-{}-{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        let _ = std::fs::remove_file(&marker);
        let script = format!(
            "sh -c 'sleep 2; : > {}' & echo started; wait",
            marker.display()
        );
        let mut launch = shell(&script);
        launch.process_group = true;
        let job = Job::spawn(6, launch).expect("spawn");

        // Wait until the grandchild is definitely running, then drop the job.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut started = false;
        while Instant::now() < deadline && !started {
            started = job
                .drain()
                .iter()
                .any(|event| matches!(event, Event::Line(line) if line == "started"));
            thread::sleep(Duration::from_millis(10));
        }
        assert!(started, "the child never reported that it had started");
        drop(job);

        // The grandchild would touch the marker at +2s if it survived.
        thread::sleep(Duration::from_millis(3500));
        assert!(
            !marker.exists(),
            "a descendant outlived its job and touched {}",
            marker.display()
        );
        let _ = std::fs::remove_file(&marker);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stop_reaches_a_tool_that_created_its_own_process_group() {
        let marker = std::env::temp_dir().join(format!(
            "kaos-nested-group-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut launch =
            shell("setsid sh -c 'echo ready; sleep 2; touch \"$KAOS_STOP_MARKER\"' & wait");
        launch.process_group = true;
        launch
            .env
            .push(("KAOS_STOP_MARKER".into(), marker.to_string_lossy().into()));
        let job = Job::spawn(99, launch).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if job
                .drain()
                .iter()
                .any(|event| matches!(event, Event::Line(line) if line == "ready"))
            {
                break;
            }
            assert!(Instant::now() < deadline, "tool never started");
            thread::sleep(Duration::from_millis(10));
        }
        let stopped = Instant::now();
        job.kill();
        assert!(collect(&job, Duration::from_secs(2)).1.is_some());
        assert!(stopped.elapsed() < Duration::from_secs(2));
        thread::sleep(Duration::from_millis(2100));
        assert!(
            !marker.exists(),
            "a tool survived Stop and performed a later action"
        );
    }
}
