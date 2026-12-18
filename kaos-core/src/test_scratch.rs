//! Sweeping stale test-scratch directories out of `/tmp`.
//!
//! Several test suites build scratch stores directly in the system temp
//! directory — registry stores, cosmos stores, session stores — named
//! `kaos-<what>-<pid>-<unique>`. The per-test cleanups (Drop impls, trailing
//! `remove_dir_all` calls) cover the tests that run to completion, but a test
//! process that is killed or panics hard mid-run leaves its stores behind.
//! Days of cargo runs pile hundreds of those up; as of 2026-10-04 the six
//! families below held ~2,650 directories and ~449 MB.
//!
//! The sweep is deliberately narrow, so that it can never touch anything a
//! live process might own:
//!
//! * only the listed prefixes match (all proven test-only: their creation
//!   sites sit inside `#[cfg(test)]` modules or write files under a registry
//!   root that only tests repoint);
//! * only *directories* are removed, and only ones whose name carries a
//!   `-<pid>-` segment that parses as a number and does not belong to a
//!   process running right now;
//! * a directory younger than [`STALE_SECS`] is left alone, so a killed run's
//!   litter from a minute ago survives until the next run sweeps it — no
//!   sweep races with the run that made it;
//! * every operation is fallible (`let _ =`), because a sweep that can fail
//!   a test would be worse than the leak it fixes.
//!
//! Call [`sweep_stale`] once per test process, from the once-per-process
//! scratch hooks (see the callers), so the rate stays one sweep per suite.

use std::time::{Duration, SystemTime};

/// Directories older than this are swept. One hour: far longer than any test
/// run, short enough that daily debris never accumulates.
pub const STALE_SECS: u64 = 3600;

/// Every directory under one of these prefixes that is test-created scratch
/// is fair game. Everything else in `/tmp` is not ours and is never touched.
pub const SCRATCH_PREFIXES: [&str; 6] = [
    "kaos-multiverse-",
    "kaos-cosmos-",
    "kaos-person-inbox-",
    "kaos-cond-",
    "kaos-visual-test-sessions-",
    "kaos-conductor-recall-",
];

fn pid_still_running(pid: u32) -> bool {
    // A process that exists and is not us. Reading /proc/<pid> is cheap and
    // needs no capabilities for our own user's processes; if the read fails
    // the pid is gone (or belongs to another user — either way, do not sweep).
    if pid == std::process::id() {
        return true;
    }
    std::path::Path::new("/proc").join(pid.to_string()).exists()
}

/// Extract the pid segment from a `kaos-<what>-<pid>-<unique>` name. The pid
/// is not always the first thing after the prefix — the cosmos and inbox
/// families put the test's name there (`kaos-cosmos-abraxas-layout-<pid>-…`)
/// — so scan for the first *wholly* numeric segment of at most seven digits:
/// the nanosecond stamps and `ThreadId(n)` tails are too long or too mixed
/// to parse as a pid, and the pid comes before both in every creation site.
fn embedded_pid(name: &str, prefix: &str) -> Option<u32> {
    let rest = name.strip_prefix(prefix)?;
    rest.split('-')
        .find_map(|segment| match segment.parse::<u32>() {
            Ok(pid) if segment.len() <= 7 => Some(pid),
            _ => None,
        })
}

fn sweep_prefix(tmp: &std::path::Path, prefix: &str, deadline: SystemTime) -> usize {
    let mut swept = 0;
    let entries = match std::fs::read_dir(tmp) {
        Ok(entries) => entries,
        Err(_) => return 0,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = match name.to_str() {
            Some(name) => name,
            None => continue,
        };
        if !name.starts_with(prefix) {
            continue;
        }
        // Directories only; the families also litter files elsewhere, but
        // those have their own lifetimes and are not ours to guess at.
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if !is_dir {
            continue;
        }
        if embedded_pid(name, prefix)
            .map(pid_still_running)
            .unwrap_or(true)
        {
            // Unparseable or held by a live process: never sweep.
            continue;
        }
        let fresh = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| t > deadline)
            .unwrap_or(true);
        if fresh {
            continue;
        }
        if std::fs::remove_dir_all(entry.path()).is_ok() {
            swept += 1;
        }
    }
    swept
}

/// Remove every stale scratch directory for the given prefixes. Returns how
/// many were removed. Never fails: unreadable entries are skipped.
pub fn sweep_stale() -> usize {
    let tmp = std::env::temp_dir();
    let deadline = SystemTime::now() - Duration::from_secs(STALE_SECS);
    SCRATCH_PREFIXES
        .iter()
        .map(|prefix| sweep_prefix(&tmp, prefix, deadline))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A prefix only this test uses, so the sweep cannot touch anything the
    /// other suites left behind, and a zero staleness threshold, so nothing
    /// here depends on timing.
    const TEST_PREFIX: &str = "kaos-test-scratch-sweep-check-";

    /// Nanosecond uniqueness for the names above, local because kaos-core
    /// cannot depend on kaos-universe for its `stamp()`.
    fn scratch_test_stamp() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            + N.fetch_add(1, Ordering::Relaxed)
    }

    fn make_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sweep_test_prefix(threshold: u64) -> usize {
        let tmp = std::env::temp_dir();
        let deadline = SystemTime::now() - Duration::from_secs(threshold);
        let entries = match std::fs::read_dir(&tmp) {
            Ok(entries) => entries,
            Err(_) => return 0,
        };
        let mut swept = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = match name.to_str() {
                Some(name) => name,
                None => continue,
            };
            if !name.starts_with(TEST_PREFIX)
                || !entry.file_type().map(|t| t.is_dir()).unwrap_or(false)
            {
                continue;
            }
            if embedded_pid(name, TEST_PREFIX)
                .map(pid_still_running)
                .unwrap_or(true)
            {
                continue;
            }
            let fresh = entry
                .metadata()
                .and_then(|m| m.modified())
                .map(|t| t > deadline)
                .unwrap_or(true);
            if fresh {
                continue;
            }
            if std::fs::remove_dir_all(entry.path()).is_ok() {
                swept += 1;
            }
        }
        swept
    }

    #[test]
    fn stale_scratch_dirs_are_swept_and_live_ones_kept() {
        // Dead-pid dirs are what the sweep exists for. 999999 is a pid no
        // process on this machine holds.
        let stale = make_dir(&format!("{TEST_PREFIX}999999-{}", scratch_test_stamp()));
        let fresh = make_dir(&format!("{TEST_PREFIX}999998-{}", scratch_test_stamp()));
        // A dir whose pid is this live process: kept in by the pid guard even
        // with a zero threshold.
        let live = make_dir(&format!(
            "{TEST_PREFIX}{}-sweep-{}",
            std::process::id(),
            scratch_test_stamp()
        ));
        // A file sharing the prefix: never touched, directories only.
        let file = std::env::temp_dir().join(format!("{TEST_PREFIX}999997-somefile"));
        std::fs::write(&file, b"keep").unwrap();

        // Everything was made a moment ago, so a sweep with a threshold in
        // the far past sweeps nothing at all — the age guard holds.
        assert_eq!(sweep_test_prefix(1_000_000_000), 0, "nothing is stale yet");
        assert!(stale.exists() && fresh.exists() && live.exists());

        // With no threshold the dead-pid dirs are swept; the live pid's dir
        // and the file survive. The count is "at least ours" rather than
        // exact, because debris from an earlier crashed run of this very
        // test is dead-pid scratch too and the sweep rightly takes it.
        let swept = sweep_test_prefix(0);
        assert!(swept >= 2, "the dead-pid dirs are swept, got {swept}");
        assert!(!stale.exists());
        assert!(!fresh.exists());
        assert!(live.exists(), "a live pid's dir must survive a sweep");
        assert!(file.exists(), "files are not swept");
        std::fs::remove_dir_all(&live).unwrap();
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn embedded_pid_parses_the_first_numeric_segment() {
        assert_eq!(
            embedded_pid("kaos-multiverse-x-123456-abc", "kaos-multiverse-x-"),
            Some(123456)
        );
        assert_eq!(
            embedded_pid("kaos-multiverse-x-", "kaos-multiverse-x-"),
            None
        );
        assert_eq!(embedded_pid("other-123", "kaos-multiverse-x-"), None);
    }

    #[test]
    fn sweep_stale_counts_the_real_families_without_failing() {
        // The public entry point over the shipped prefixes; on this machine
        // the number is whatever the last sweep left, but it must not panic
        // and must never be negative.
        let _swept = sweep_stale();
    }
}
