//! The Rebis module collection, fetched rather than vendored.
//!
//! `fmzbl/rebis-collection` is its own repository, and kaos carried it as a git
//! submodule: a pinned gitlink, a `.gitmodules` entry, and a second step —
//! `git submodule update --init` — that a fresh clone had to know to take. It
//! did not take it here, so the directory sat empty and every `(# name)` that
//! wanted a collection module resolved nothing, which looks exactly like a
//! module that does not exist.
//!
//! A submodule is the right shape for source you build against. It is the wrong
//! shape for a library of Rebis modules a person imports at runtime: the version
//! that matters is the current one, not the one someone last remembered to bump
//! the pointer to, and the cost of being wrong is a failed import rather than a
//! failed build.
//!
//! So kaos fetches it, once, into its own cache beside the sigils and the runs.
//! [`ensure`] is the whole of it: present, do nothing; absent, shallow-clone.
//!
//! # What does the fetching
//!
//! The BINARY, at startup — never this library, and never a module resolution.
//! [`crate::sigils::resolve_collection_module`] looks in the cache like it looks
//! in every other candidate directory, with no network anywhere near it. That
//! division is deliberate: a library that reached the network from inside an
//! import would make every test of module resolution a test that clones a
//! repository, and would turn one missing file into an outbound request at a
//! moment nobody chose.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the collection lives.
pub const URL: &str = "https://github.com/fmzbl/rebis-collection.git";

/// The setting that turns fetching off.
///
/// Default ON — "kaos fetches it" is the point. The switch exists for the two
/// cases where reaching the network is wrong rather than helpful: a machine with
/// no route to GitHub, where the attempt is a delay that buys nothing, and a
/// build that must be reproducible from what it already has.
pub const FETCH_ENV: &str = "KAOS_COLLECTION_FETCH";

/// The cache directory, beside the other things kaos keeps for itself.
///
/// Honours `KAOS_SESSION_DIR` like the run store does, so a test or a scratch
/// session can point the whole of kaos's private state somewhere else and get
/// this with it.
#[must_use]
pub fn cache_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("KAOS_SESSION_DIR")
        .map(PathBuf::from)
        .filter(|dir| !dir.as_os_str().is_empty())
    {
        return dir.join("rebis-collection");
    }
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(".kaos").join("rebis-collection")
}

/// The modules directory inside a checkout, when it holds one.
///
/// The collection keeps its modules under `modules/`; a checkout that does not
/// have that directory is a clone that failed part-way or something else
/// entirely, and answering `None` for it keeps a broken cache from being
/// reported as a working collection.
#[must_use]
pub fn modules_in(root: &Path) -> Option<PathBuf> {
    let modules = root.join("modules");
    modules.is_dir().then_some(modules)
}

/// The cached collection's modules, if it has been fetched.
///
/// Pure disk. Safe to call from anywhere, including a module resolution.
#[must_use]
pub fn cached() -> Option<PathBuf> {
    modules_in(&cache_root())
}

/// Whether fetching is allowed.
#[must_use]
pub fn fetching() -> bool {
    match std::env::var(FETCH_ENV) {
        Ok(raw) => crate::chaos::truthy(&raw),
        // Unset means yes. The config file is consulted so it can be turned off
        // durably, but absence is not a refusal.
        Err(_) => crate::config::value(FETCH_ENV).is_none_or(|raw| crate::chaos::truthy(&raw)),
    }
}

/// Make the collection available, fetching it if it is not.
///
/// Answers the modules directory, or why it could not be had. Shallow, because
/// nothing here wants the history: this is a library of modules to read, not a
/// repository to work in.
///
/// # Errors
///
/// Returns a message when fetching is disabled, `git` is unavailable, or the
/// clone fails. Every caller should treat that as "no collection" rather than as
/// fatal — an import that cannot be resolved is a diagnostic the language
/// already knows how to report, and a machine with no network should still be
/// able to run a program that imports nothing.
pub fn ensure() -> Result<PathBuf, String> {
    if let Some(modules) = cached() {
        return Ok(modules);
    }
    if !fetching() {
        return Err(format!(
            "{FETCH_ENV} is off, so the collection was not fetched"
        ));
    }
    clone_into(URL, &cache_root())
}

/// Shallow-clone `url` into `root` and answer its modules directory.
///
/// Separated from [`ensure`] so the clone can be exercised against a local
/// repository: the one part of this that runs `git` is the part most worth a
/// test, and a test that reached GitHub would be a test of somebody's network.
///
/// # Errors
///
/// Returns a message when the directory cannot be prepared, `git` cannot be
/// run, the clone fails, or what arrived is not a collection.
fn clone_into(url: &str, root: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = root.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    // A directory that exists without `modules/` is a previous attempt that did
    // not finish. Cloning into it would fail on "not an empty directory" and
    // leave the same wreckage for the next run to trip over.
    if root.exists() {
        std::fs::remove_dir_all(root)
            .map_err(|error| format!("could not clear {}: {error}", root.display()))?;
    }
    let output = Command::new("git")
        .args(["clone", "--depth", "1", "--quiet", url])
        .arg(root)
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
        // Cleared rather than left behind, so a failed fetch is retried next
        // time instead of being mistaken for a checkout.
        let _ = std::fs::remove_dir_all(root);
        return Err(if reason.is_empty() {
            format!("git clone {url} failed")
        } else {
            reason
        });
    }
    modules_in(root).ok_or_else(|| format!("{url} was cloned but has no modules/ directory"))
}

/// Bring an already-fetched collection up to date.
///
/// Separate from [`ensure`], and never automatic. The collection is a library
/// somebody reads; silently changing what a program's imports resolve to
/// between two runs is not an improvement, it is a program that stopped being
/// reproducible.
///
/// # Errors
///
/// Returns a message when there is nothing fetched yet, or the fetch fails.
pub fn refresh() -> Result<PathBuf, String> {
    let root = cache_root();
    if !root.join(".git").is_dir() {
        return ensure();
    }
    let output = Command::new("git")
        .args(["-C"])
        .arg(&root)
        .args(["pull", "--depth", "1", "--quiet", "--ff-only"])
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if reason.is_empty() {
            "git pull failed".to_string()
        } else {
            reason
        });
    }
    modules_in(&root).ok_or_else(|| format!("{} has no modules/ directory", root.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::SESSION_DIR_LOCK;

    #[test]
    fn the_cache_follows_the_session_directory() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scratch = std::env::temp_dir().join(format!("kaos-collection-{}", std::process::id()));
        std::env::set_var("KAOS_SESSION_DIR", &scratch);
        assert_eq!(cache_root(), scratch.join("rebis-collection"));
        std::env::remove_var("KAOS_SESSION_DIR");
        assert!(cache_root().ends_with(".kaos/rebis-collection"));
    }

    #[test]
    fn a_checkout_without_modules_is_not_a_collection() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scratch = std::env::temp_dir().join(format!(
            "kaos-collection-partial-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let root = scratch.join("rebis-collection");
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var("KAOS_SESSION_DIR", &scratch);
        // A clone that failed part-way looks exactly like this, and reporting it
        // as a working collection is how one missing file becomes every import
        // silently resolving nothing.
        assert_eq!(cached(), None);
        std::fs::create_dir_all(root.join("modules")).unwrap();
        assert_eq!(cached(), Some(root.join("modules")));
        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn fetching_is_on_unless_it_is_turned_off() {
        // The same lock, though this touches no session directory: it is the
        // one that serialises tests writing PROCESS-WIDE environment, and this
        // test removes `FETCH_ENV` — which
        // `a_refusal_to_fetch_says_so_rather_than_reporting_no_collection`
        // needs set for the length of one `ensure()`. Unlocked, whichever ran
        // second lost, and the refusal test failed only in full-suite runs.
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::set_var(FETCH_ENV, "0");
        assert!(!fetching());
        std::env::set_var(FETCH_ENV, "1");
        assert!(fetching());
        std::env::remove_var(FETCH_ENV);
        // Absence is not a refusal: "kaos fetches it" is the point, and a
        // switch nobody set should not mean no.
        assert!(fetching() || crate::config::value(FETCH_ENV).is_some());
    }

    /// A real git repository holding one module, to clone from.
    fn origin_repo(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "kaos-collection-origin-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("modules/money")).unwrap();
        std::fs::write(root.join("modules/money/bootstrap.rebis"), "\"seed\"\n").unwrap();
        let git = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .output()
                .expect("git")
                .status
                .success();
            assert!(ok, "git {args:?} failed");
        };
        git(&["init", "--quiet"]);
        git(&["config", "user.email", "test@example.invalid"]);
        git(&["config", "user.name", "test"]);
        git(&["add", "-A"]);
        git(&["commit", "--quiet", "-m", "the collection"]);
        root
    }

    #[test]
    fn a_fetch_brings_the_modules_and_a_partial_attempt_is_cleared_first() {
        let origin = origin_repo("fetch");
        let into = std::env::temp_dir().join(format!(
            "kaos-collection-into-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&into);
        // The wreckage of a clone that died part-way. Cloning into it would fail
        // on "not an empty directory" and leave the next run the same problem.
        std::fs::create_dir_all(into.join("half-written")).unwrap();

        let modules = clone_into(origin.to_str().unwrap(), &into).expect("clone");
        assert_eq!(modules, into.join("modules"));
        assert!(modules.join("money/bootstrap.rebis").is_file());
        assert!(
            !into.join("half-written").exists(),
            "the partial attempt should have been cleared, not cloned around"
        );

        let _ = std::fs::remove_dir_all(&origin);
        let _ = std::fs::remove_dir_all(&into);
    }

    #[test]
    fn a_failed_fetch_leaves_nothing_that_could_be_mistaken_for_a_collection() {
        let into = std::env::temp_dir().join(format!(
            "kaos-collection-failed-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&into);
        let error = clone_into("/definitely/not/a/repository/anywhere", &into)
            .expect_err("that is not a repository");
        assert!(!error.is_empty(), "the reason git gave travels with it");
        // Left behind, it would be found by `cached()` next time and reported as
        // a working collection with no modules in it.
        assert!(!into.exists(), "a failed clone must not leave a directory");
    }

    #[test]
    fn a_refusal_to_fetch_says_so_rather_than_reporting_no_collection() {
        let _guard = SESSION_DIR_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let scratch = std::env::temp_dir().join(format!(
            "kaos-collection-off-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::env::set_var("KAOS_SESSION_DIR", &scratch);
        std::env::set_var(FETCH_ENV, "0");
        // Deliberately distinguishable from a fetch that was tried and failed:
        // one is a decision, the other is a problem.
        let error = ensure().expect_err("nothing cached and fetching off");
        assert!(error.contains(FETCH_ENV), "{error}");
        std::env::remove_var(FETCH_ENV);
        std::env::remove_var("KAOS_SESSION_DIR");
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
