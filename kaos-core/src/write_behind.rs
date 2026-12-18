//! Files the window saves, written off the window's thread.
//!
//! The window saved its state and its run records with ordinary writes on
//! the thread that draws it. On a busy disk creating even a small file waits
//! on the filesystem journal, and the window waited with it: measured hangs of
//! 9 to 28 seconds inside `open`, long enough for the desktop to offer to quit
//! the app. Here one thread writes, in the order asked, each file atomically
//! (a temporary file renamed over it). A newer write of a file still waiting
//! replaces the older one, so a burst of saves costs one write.
//!
//! [`read`] answers with a file's pending contents, so nothing in this
//! process reads a save that has not reached the disk yet. [`run`] queues
//! other disk work that must keep its order, such as messages appended to a
//! running turn's inbox. [`flush`] waits for all of it, for a window that is
//! closing.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};

#[derive(Default)]
struct Pending {
    /// Files in the order they were first asked for.
    order: VecDeque<PathBuf>,
    /// The latest contents of each, and how many times it was asked for.
    latest: HashMap<PathBuf, (u64, String)>,
    /// Ordered disk work, run before any waiting file.
    tasks: VecDeque<Task>,
    /// A task is running and has not finished.
    busy: bool,
    /// The first error since it was last taken.
    error: Option<String>,
}

type Task = Box<dyn FnOnce() -> Result<(), String> + Send>;

enum Job {
    Task(Task),
    File(PathBuf, u64, String),
}

struct Writer {
    pending: Mutex<Pending>,
    /// Signalled when work arrives and when a write lands.
    changed: Condvar,
}

fn writer() -> &'static Writer {
    static WRITER: OnceLock<&'static Writer> = OnceLock::new();
    WRITER.get_or_init(|| {
        let writer: &'static Writer = Box::leak(Box::new(Writer {
            pending: Mutex::new(Pending::default()),
            changed: Condvar::new(),
        }));
        std::thread::Builder::new()
            .name("kaos-write-behind".into())
            .spawn(move || work(writer))
            .expect("the write-behind thread starts");
        writer
    })
}

fn work(writer: &'static Writer) {
    loop {
        let job = {
            let mut pending = lock(writer);
            loop {
                if let Some(task) = pending.tasks.pop_front() {
                    pending.busy = true;
                    break Job::Task(task);
                }
                if let Some(path) = pending.order.front().cloned() {
                    let (generation, contents) = pending.latest[&path].clone();
                    break Job::File(path, generation, contents);
                }
                pending = writer
                    .changed
                    .wait(pending)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        };
        let (path, generation, contents) = match job {
            Job::Task(task) => {
                let done = task();
                let mut pending = lock(writer);
                if let Err(error) = done {
                    pending.error.get_or_insert(error);
                }
                pending.busy = false;
                writer.changed.notify_all();
                continue;
            }
            Job::File(path, generation, contents) => (path, generation, contents),
        };
        let written = atomic(&path, &contents);
        let mut pending = lock(writer);
        if let Err(error) = written {
            pending
                .error
                .get_or_insert_with(|| format!("could not save {}: {error}", path.display()));
        }
        pending.order.pop_front();
        // Asked for again while this write ran: it goes back in line, and
        // `read` keeps answering with the newer contents meanwhile.
        if pending.latest[&path].0 == generation {
            pending.latest.remove(&path);
        } else {
            pending.order.push_back(path);
        }
        writer.changed.notify_all();
    }
}

fn lock(writer: &Writer) -> std::sync::MutexGuard<'_, Pending> {
    writer
        .pending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("wb{}.tmp", std::process::id()));
    std::fs::write(&temporary, contents)?;
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

/// Save `contents` to `path` without waiting for the disk.
pub fn write(path: impl Into<PathBuf>, contents: impl Into<String>) {
    let path = path.into();
    let writer = writer();
    let mut pending = lock(writer);
    let generation = pending.latest.get(&path).map_or(0, |(n, _)| n + 1);
    if generation == 0 {
        pending.order.push_back(path.clone());
    }
    pending.latest.insert(path, (generation, contents.into()));
    writer.changed.notify_all();
}

/// Run `task` off the caller's thread, after every task queued before it.
/// An error it returns is kept for [`take_error`].
pub fn run(task: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let writer = writer();
    lock(writer).tasks.push_back(Box::new(task));
    writer.changed.notify_all();
}

/// A file's contents as this process last saved them: pending, or on disk.
///
/// # Errors
///
/// Reading the file failed and no write of it is pending.
pub fn read(path: &Path) -> std::io::Result<String> {
    if let Some((_, contents)) = lock(writer()).latest.get(path) {
        return Ok(contents.clone());
    }
    std::fs::read_to_string(path)
}

/// Every path with contents still waiting to be written, in no particular
/// order. A reader that ENUMERATES the filesystem — a directory listing —
/// cannot otherwise see a first save whose file does not exist on the disk
/// yet; [`read`] alone only helps where a file is already there to be
/// replaced.
#[must_use]
pub fn pending_paths() -> Vec<PathBuf> {
    lock(writer()).latest.keys().cloned().collect()
}

/// Wait until every write asked for so far has reached the disk.
pub fn flush() {
    let writer = writer();
    let mut pending = lock(writer);
    while !pending.order.is_empty() || !pending.tasks.is_empty() || pending.busy {
        pending = writer
            .changed
            .wait(pending)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

/// The first write that failed since this was last asked, if any.
pub fn take_error() -> Option<String> {
    lock(writer()).error.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-write-behind-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_last_save_wins_and_reads_never_go_back() {
        let dir = scratch("last");
        let path = dir.join("nested/state.json");
        for n in 0..200 {
            write(&path, n.to_string());
            assert_eq!(
                read(&path).unwrap(),
                n.to_string(),
                "a read saw an older save"
            );
        }
        flush();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "199");
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|entry| entry.path() != path)
            .collect();
        assert!(leftovers.is_empty(), "temporary files left: {leftovers:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tasks_keep_their_order() {
        let dir = scratch("tasks");
        let log = dir.join("log");
        for n in 0..50 {
            let log = log.clone();
            run(move || {
                use std::io::Write;
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&log)
                    .map_err(|e| e.to_string())?;
                writeln!(file, "{n}").map_err(|e| e.to_string())
            });
        }
        flush();
        let lines: Vec<String> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(lines, (0..50).map(|n| n.to_string()).collect::<Vec<_>>());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_write_is_reported_and_does_not_stop_the_rest() {
        let dir = scratch("error");
        let blocker = dir.join("file");
        std::fs::write(&blocker, "").unwrap();
        // A directory cannot be created under a file.
        write(blocker.join("child.json"), "lost");
        write(dir.join("kept.json"), "kept");
        flush();
        assert!(take_error().is_some_and(|error| error.contains("child.json")));
        assert_eq!(
            std::fs::read_to_string(dir.join("kept.json")).unwrap(),
            "kept"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
