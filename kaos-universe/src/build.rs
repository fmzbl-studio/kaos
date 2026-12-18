//! Which build of `kaos` a long-lived process is running, and whether a newer
//! one has replaced it on disk.
//!
//! The Demiurge and Abraxas's scheduler run for days. A rebuild replaced
//! `~/.cargo/bin/kaos`, but they went on running the code they started with —
//! opening the multiverse again only woke the old host, and fixes sat
//! compiled and installed but not live (observed: a two-day-old host stuck in
//! one pass while the fixed binary waited beside it). Each such process now
//! notes the build it runs and, once a different binary has settled at that
//! path, hands its work over to it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long a new binary must sit unchanged before it counts: an install
/// copies it in pieces, and a half-written binary cannot run.
const SETTLED: Duration = Duration::from_secs(5);

/// The identity of one binary file: its inode where there is one, its size
/// and its modification time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    inode: u64,
    len: u64,
    modified: Option<SystemTime>,
}

impl Identity {
    fn of(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(meta);
        #[cfg(not(unix))]
        let inode = 0;
        Self {
            inode,
            len: meta.len(),
            modified: meta.modified().ok(),
        }
    }
}

/// The build this process runs.
#[derive(Debug, Clone)]
pub struct Build {
    path: PathBuf,
    running: Identity,
}

impl Build {
    /// The build this process is running. The identity is taken from the
    /// running image where the system exposes it (`/proc/self/exe` follows the
    /// image even after its file was replaced), so a process started just
    /// before an install still knows it is the old build.
    #[must_use]
    pub fn running() -> Option<Self> {
        let path = std::env::current_exe().ok()?;
        // Linux names a replaced image "<path> (deleted)"; the path is what a
        // successor is started from.
        let path = PathBuf::from(
            path.to_string_lossy()
                .trim_end_matches(" (deleted)")
                .to_string(),
        );
        let image = std::fs::metadata("/proc/self/exe").or_else(|_| std::fs::metadata(&path));
        Some(Self {
            running: Identity::of(&image.ok()?),
            path,
        })
    }

    /// The path this build was started from, where a successor is installed.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The build of the binary at `path` as it is now.
    #[must_use]
    pub fn at(path: &Path) -> Option<Self> {
        Some(Self {
            running: Identity::of(&std::fs::metadata(path).ok()?),
            path: path.to_path_buf(),
        })
    }

    /// The binary that replaced this build, once one has settled at its
    /// path: a different file, not empty, unchanged for `SETTLED`.
    #[must_use]
    pub fn replaced(&self) -> Option<PathBuf> {
        let meta = std::fs::metadata(&self.path).ok()?;
        let now = Identity::of(&meta);
        if now == self.running || meta.len() == 0 || !meta.is_file() {
            return None;
        }
        let settled = now
            .modified
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age >= SETTLED);
        settled.then(|| self.path.clone())
    }
}

/// Whether the process `pid` runs an older build than the binary at `path`
/// now holds. Only answerable where `/proc` exposes a process's image; false
/// elsewhere.
#[must_use]
pub fn stale(pid: u32, path: &Path) -> bool {
    match (
        std::fs::metadata(format!("/proc/{pid}/exe")),
        std::fs::metadata(path),
    ) {
        (Ok(image), Ok(file)) => Identity::of(&image) != Identity::of(&file),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_binary_is_seen_once_it_has_settled() {
        let dir = std::env::temp_dir().join(format!("kaos-build-{}", crate::stamp()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("kaos");
        std::fs::write(&path, "old build").unwrap();
        let build = Build::at(&path).unwrap();
        assert_eq!(
            build.replaced(),
            None,
            "the running build is not its own replacement"
        );

        // An install writes a new file and renames it into place.
        let fresh = dir.join(".kaos.new");
        std::fs::write(&fresh, "the new build, longer").unwrap();
        std::fs::rename(&fresh, &path).unwrap();
        assert_eq!(
            build.replaced(),
            None,
            "a binary still being installed is not used"
        );

        let settled = SystemTime::now() - Duration::from_secs(30);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(settled)
            .unwrap();
        assert_eq!(build.replaced(), Some(path.clone()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn this_process_knows_its_own_build() {
        let build = Build::running().unwrap();
        assert_eq!(build.replaced(), None);
        assert!(!stale(std::process::id(), &build.path));
    }
}
