//! Record slow UI frames without doing diagnostic I/O on the UI thread.
//! Timing records contain only stage names and durations, never chat content.

use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

const SLOW: Duration = Duration::from_millis(50);
const STAGES: usize = 20;
static WRITER: OnceLock<mpsc::SyncSender<Sample>> = OnceLock::new();

#[derive(Clone, Copy, Default)]
struct Stage {
    name: &'static str,
    micros: u64,
}

struct Sample {
    total_micros: u64,
    stages: [Stage; STAGES],
    count: usize,
}

pub(crate) fn install() {
    WRITER.get_or_init(|| {
        let (sender, receiver) = mpsc::sync_channel::<Sample>(8);
        let path = crate::crash::log_path().with_file_name("performance.jsonl");
        let _ = std::thread::Builder::new()
            .name("visual-frame-log".into())
            .spawn(move || {
                use std::io::Write;
                for sample in receiver {
                    let stages: serde_json::Map<String, serde_json::Value> = sample.stages
                        [..sample.count]
                        .iter()
                        .map(|stage| (stage.name.into(), serde_json::json!(stage.micros as f64 / 1000.0)))
                        .collect();
                    let record = serde_json::json!({
                        "unix_ms":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(),
                        "pid":std::process::id(),"frame_ms":sample.total_micros as f64 / 1000.0,
                        "stages_ms":stages
                    });
                    // Bound disk history too. Diagnostic failure must not affect
                    // the application or queue an unbounded backlog of frames.
                    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 2 * 1024 * 1024) {
                        let _ = std::fs::rename(&path, path.with_extension("previous.jsonl"));
                    }
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                        let _ = writeln!(file, "{record}");
                    }
                }
            });
        sender
    });
}

/// What the window did before a person could see it, one span per step. The
/// frame log above starts too late to see any of this.
static STARTUP: std::sync::Mutex<Vec<(&'static str, Instant)>> = std::sync::Mutex::new(Vec::new());

/// Mark the end of one startup step. Cheap, and a no-op after [`startup_done`].
pub(crate) fn startup(step: &'static str) {
    if let Ok(mut marks) = STARTUP.lock() {
        if marks.first().is_none_or(|(name, _)| *name != "done") {
            marks.push((step, Instant::now()));
        }
    }
}

static STARTUP_FRAMES: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// A frame is starting. The gap before the second is the first frame reaching
/// the screen: painting its atlas and presenting.
pub(crate) fn startup_frame_begins() {
    match STARTUP_FRAMES.load(std::sync::atomic::Ordering::Relaxed) {
        0 => startup("before_first_frame"),
        1 => startup("first_paint"),
        _ => {}
    }
}

/// A frame finished; two of them is the end of starting up.
pub(crate) fn startup_frame_ends() {
    let seen = STARTUP_FRAMES.load(std::sync::atomic::Ordering::Relaxed);
    match seen {
        0 => startup("first_frame"),
        1 => {
            startup("second_frame");
            startup_done();
        }
        _ => return,
    }
    STARTUP_FRAMES.store(seen + 1, std::sync::atomic::Ordering::Relaxed);
}

/// Milliseconds from `exec` to now, from the kernel's own clock for this process.
#[cfg(target_os = "linux")]
fn since_exec_ms() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // Field 22, counted past the parenthesised name, which may hold spaces.
    let started: f64 = stat
        .rsplit(')')
        .next()?
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()?;
    let uptime: f64 = std::fs::read_to_string("/proc/uptime")
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some((uptime - started / 100.0) * 1000.0)
}

#[cfg(not(target_os = "linux"))]
fn since_exec_ms() -> Option<f64> {
    None
}

/// The first frame is up: write the spans once, off the window's thread, and
/// print them too when `KAOS_STARTUP_TRACE` is set.
pub(crate) fn startup_done() {
    let Some(marks) = STARTUP.lock().ok().map(|mut marks| {
        let taken = std::mem::take(&mut *marks);
        marks.push(("done", Instant::now()));
        taken
    }) else {
        return;
    };
    let (Some(first), false) = (marks.first(), marks.is_empty()) else {
        return;
    };
    let total = since_exec_ms();
    let mut previous = first.1;
    let mut steps = serde_json::Map::new();
    for (name, at) in &marks {
        let ms = at.duration_since(previous).as_secs_f64() * 1000.0;
        steps.insert(
            (*name).into(),
            serde_json::json!((ms * 10.0).round() / 10.0),
        );
        previous = *at;
    }
    let record =
        serde_json::json!({"pid":std::process::id(),"since_exec_ms":total,"startup_ms":steps});
    if std::env::var_os("KAOS_STARTUP_TRACE").is_some() {
        eprintln!("{record}");
    }
    let path = crate::crash::log_path().with_file_name("performance.jsonl");
    let _ = std::thread::Builder::new()
        .name("visual-startup-log".into())
        .spawn(move || {
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(file, "{record}");
            }
        });
}

pub(crate) struct Frame {
    started: Instant,
    previous: Instant,
    stages: [Stage; STAGES],
    count: usize,
}

impl Frame {
    pub(crate) fn begin() -> Self {
        let started = Instant::now();
        Self {
            started,
            previous: started,
            stages: [Stage::default(); STAGES],
            count: 0,
        }
    }

    pub(crate) fn mark(&mut self, name: &'static str) {
        let now = Instant::now();
        if self.count < STAGES {
            self.stages[self.count] = Stage {
                name,
                micros: now.duration_since(self.previous).as_micros() as u64,
            };
            self.count += 1;
        }
        self.previous = now;
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        let elapsed = self.started.elapsed();
        if elapsed >= SLOW {
            if let Some(writer) = WRITER.get() {
                let _ = writer.try_send(Sample {
                    total_micros: elapsed.as_micros() as u64,
                    stages: self.stages,
                    count: self.count,
                });
            }
        }
    }
}
