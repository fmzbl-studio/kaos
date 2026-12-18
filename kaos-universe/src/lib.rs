// SPDX-License-Identifier: AGPL-3.0-only
//! # The Universe
//!
//! Everything Kaos has running, as one model: the Gods, the beings inside
//! them, the laws they all obey, the vigils that keep some of them awake, the
//! rituals that change any of it, and the Chronicle that remembers what
//! happened.
//!
//! The point of this crate is that the Universe is not a screen. A ritual cast
//! from a shell, from the terminal app's `/pleroma`, and from the visual God
//! workspace is the same program, planned by the same planner, producing the
//! same typed [`Rite`]s against the same files on disk. The window is one host
//! among three.
//!
//! ## The layers
//!
//! - [`root`] — where a Pleroma lives: the machine's home, or a project
//!   repository that carries its own under `.pleroma/`.
//! - [`multiverse`] — more than one of everything: a multiverse holds
//!   universes, and two of them share nothing but Abraxas.
//! - [`universes`] — the registry: many universes, their state, and the bonds
//!   that make what happens in one reach the Gods of another.
//! - [`cosmos`] — what exists, read from the God store. A snapshot, never a lock.
//! - [`rite`] — the typed effects a ritual can have. Nothing else changes the Universe.
//! - [`ritual`] — a Rebis program to a plan of rites. Fires no model; pure and
//!   transactional, so a ritual that fails anywhere changes nothing.
//! - [`library`] — the Rebis framework itself: `(# pleroma/core)` and friends,
//!   bundled with the binary, plus the rituals a person writes.
//! - [`law`] — standing instructions every being reads, in force until repealed.
//! - [`hints`] — how many hint shots a universe's beings get per run.
//! - [`vigil`] — what makes a being permanent: an interval and a charge.
//! - [`incarnation`] — any being, printed back as the Rebis that would create it.
//! - [`chronicle`] — the Universe's memory: an append-only text database of
//!   facts, and the structure that emerges from folding it.
//! - [`abraxas`] — the lord of the multiverse: plain words in, a planned
//!   ritual out, with the planner as the only authority.
//! - [`simulation`] — the multiverse as a deterministic four-dimensional
//!   simulation: galaxies, stars, planets, sigils, filaments and comets.
//! - [`delivery`] — how a plan reaches the hosts that can apply it.
//! - [`host`] — the Universe with nothing open: a background process that
//!   drains the inboxes, founds the Gods a genesis asks for, and keeps every
//!   universe of every multiverse running without a window.
//! - [`command`] — the terminal surface, shared by `kaos pleroma` and `/pleroma`.
//!
//! ## Where it lives
//!
//! Gods live in `<session store>/god/<id>/`. The Universe is their sibling,
//! `<session store>/god/.universe/`: laws, rituals, the chronicle, cast history
//! and the inbox for work only a running host can do. The leading dot keeps it
//! out of the God listing, which accepts hex ids only.

use std::path::{Path, PathBuf};

use serde_json::Value;

pub mod abraxas;
pub mod admission;
pub mod app;
pub mod atlas;
pub mod attention;
pub mod build;
pub mod chronicle;
pub mod command;
pub mod cosmos;
pub mod delivery;
pub mod delivery_dispatch;
pub mod demiurge;
pub mod dispatch_protocol;
pub mod dominion;
pub mod hints;
pub mod host;
pub mod imaginary;
pub mod incarnation;
pub mod janitor;
pub mod law;
pub mod library;
pub mod logos;
pub mod mail;
pub mod migration;
pub mod multiverse;
pub mod naming;
pub mod plane;
pub mod plugins;
pub mod project;
pub mod queue_key;
pub mod rebuild;
pub mod record;
pub mod rite;
pub mod ritual;
pub mod recovery_matrix;
pub mod run_log;
pub mod root;
pub mod simulation;
pub mod stall;
pub mod steward;
pub mod survey;
pub mod task_queue;
pub mod theurgy;
pub mod time;
pub mod turn_ladder;
pub mod universes;
pub mod upward;
pub mod view;
pub mod vigil;
pub mod workspace;

pub use chronicle::{Chronicle, Fact};
pub use cosmos::{Being, Cosmos, God};
pub use law::Law;
pub use multiverse::{Catalog, Multiverse};
pub use rite::Rite;
pub use ritual::{plan, Casting};
pub use recovery_matrix::{
    after_cancellation, explain_what_already_ran, inspect_external_write, note_verdict,
    recover_before_dispatch, replay_committed_receipt, Advance, CancellationReport,
    ExternalVerdict, ExternalWrite, PreDispatchRecovery, Projection,
};
pub use run_log::{BudgetProfile, Dispatch, DispatchKey, Lease, LeaseState, RunLog};
pub use universes::{Flow, Gods, Registry, Universe};
pub use vigil::Vigil;

/// The directory holding every God workspace — the active [`root::Root`]'s.
#[must_use]
pub fn god_store() -> PathBuf {
    root::Root::active().god_store()
}

/// The God store a registry's Gods live in.
///
/// A universe's `members.json` holds ids, and an id is a directory in the God
/// store — so dissolving a universe *and* its Gods has to know where those
/// directories are. The layout is fixed: `<store>/<id>/` for each God beside
/// `<store>/.universe/`, and a non-primordial multiverse's registry is a folder
/// inside that. So the store is whatever sits above the `.universe` component,
/// however many multiverse folders hang below it.
///
/// A path with no `.universe` in it is a registry somebody opened on a scratch
/// directory — which is what a test does, and what nothing else can. Answering
/// with the directory itself keeps the walk honest and inert: there is no God
/// store to reach from there, so nothing outside that scratch tree is ever
/// touched. Answering with the *real* store would be the one mistake this
/// function could make that nobody would forgive.
#[must_use]
pub fn god_store_of(registry_root: &Path) -> PathBuf {
    let mut here = registry_root;
    loop {
        if here.file_name().is_some_and(|name| name == ".universe") {
            return here
                .parent()
                .map_or_else(|| here.to_path_buf(), Path::to_path_buf);
        }
        match here.parent() {
            Some(parent) => here = parent,
            None => return registry_root.to_path_buf(),
        }
    }
}

/// Refuse a God some window is holding, and say whose it is by name.
///
/// The one rule every surface agrees on: a workspace is a directory some
/// running process may be writing to, and its advisory lock — the same file
/// lock `cosmos::locked` answers with — says whether somebody is. Nothing
/// outside this function deletes a God's files, so there is one place that
/// decides who may go.
///
/// # Errors
///
/// The name a refusal speaks: the workspace's own name when it has one.
fn named_god(root: &Path, god: &str) -> String {
    std::fs::read_to_string(root.join("meta.json"))
        .ok()
        .and_then(|text| {
            serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|meta| meta["name"].as_str().map(str::to_string))
        })
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| god.to_string())
}

/// Returns a message naming the God when a window holds it.
pub fn refuse_open(store: &Path, god: &str) -> Result<(), String> {
    let root = store.join(god);
    if !root.join("workspace.json").is_file() {
        return Ok(());
    }
    if cosmos::locked(&root) {
        return Err(format!(
            "{} is open in a window; unmake it there",
            named_god(&root, god)
        ));
    }
    Ok(())
}

/// Delete a God's whole workspace, refusing one a window is holding open.
///
/// A God whose directory is already gone has only a record left, and the
/// record is cut all the same — that is what keeps `ls` from counting a God
/// that no longer exists.
///
/// # Errors
///
/// Returns a message when the workspace is open elsewhere or cannot be removed.
pub fn unmake_god(store: &Path, god: &str) -> Result<(), String> {
    unmake_gods(store, std::slice::from_ref(&god.to_string()))
}

/// Unmake many Gods in one pass.
///
/// The same removal as [`unmake_god`], with the two things that make a
/// thousand of them different from one done once instead of once each:
///
/// - The membership sweep. Cutting one God's record reads and rewrites every
///   universe of every multiverse; doing that per God turns a bulk unmake into
///   a quadratic pile of small writes. Here every record goes in a single pass.
/// - The erasing itself. A real workspace is a few hundred files, so a few
///   hundred Gods is a hundred thousand unlinks — seconds of a window painting
///   nothing, on the one thread that paints. Each doomed workspace is *moved*
///   instead, which is one rename, and the tree is erased behind the caller on
///   another thread. A rename inside the store is atomic, so the moment this
///   returns nothing lists them, which is what "unmade" has to mean.
///
/// # Errors
///
/// Returns a message when a workspace is open elsewhere — checked for all of
/// them before any is touched — or when one cannot be moved aside.
pub fn unmake_gods(store: &Path, gods: &[String]) -> Result<(), String> {
    // Ask first, take afterwards: a God somebody is working in refuses the
    // whole batch rather than leaving it half-taken.
    for god in gods {
        refuse_open(store, god)?;
    }
    for god in gods {
        retire(store, god)?;
    }
    // Membership is a list the Universe keeps, not a fact about the directory,
    // so it does not go away when the workspace does. The sweep goes across
    // every multiverse, because one id is claimed in exactly one place and must
    // be let go of in all of them. Guarded on the Universe existing at all: a
    // store that never had one has nothing here to correct, and opening a
    // registry would write one into it.
    let universe_dir = universe_dir_in(store);
    if universe_dir.is_dir() {
        if let Ok(registry) = universes::Registry::open_in(&universe_dir) {
            let _ = unplace_many(&registry, gods);
        }
    }
    erase_retired(store);
    Ok(())
}

/// Where a workspace waits between being unmade and being erased. Not a God
/// id — no listing that scans the store will read it as one.
fn retired_dir(store: &Path) -> PathBuf {
    store.join(".unmade")
}

/// Move one workspace out of the store, or erase it where it stands when it
/// cannot be moved. Returns with nothing done when there is no workspace
/// there: a God whose directory is already gone still has its record cut.
fn retire(store: &Path, god: &str) -> Result<(), String> {
    let root = store.join(god);
    if !root.join("workspace.json").is_file() {
        return Ok(());
    }
    // The rename is the moment the check leaves open: take the workspace's
    // own advisory lock across it, so a lock taken after `refuse_open` looked
    // is still refused here. Sharing the window's lock makes this mutual — a
    // window holds it while it edits; retire holds it while it moves the
    // directory; neither moves what the other is writing. No caller of
    // `retire` holds it already, so acquiring it here cannot self-conflict.
    let _lock = crate::workspace::Lock::acquire(&root).map_err(|e| {
        format!(
            "{} is open in a window; unmake it there ({e})",
            named_god(&root, god)
        )
    })?;
    let waiting = retired_dir(store);
    if std::fs::create_dir_all(&waiting).is_ok() {
        let aside = waiting.join(format!("{god}-{}", stamp()));
        if std::fs::rename(&root, &aside).is_ok() {
            return Ok(());
        }
    }
    // Nowhere to move it to — a store somebody made read-only but for the
    // workspaces, or a rename the platform refused. Erasing in place is
    // slower, and still correct: the lock was taken above and refused every
    // workspace a holder kept, so nothing held is ever erased here.
    std::fs::remove_dir_all(&root).map_err(|e| e.to_string())
}

/// The sweepers, while they run, keyed by their store. A window keeps painting
/// over them; a shell that is about to exit waits for all of them through
/// [`finish_unmaking`]. Keeping one handle per store matters because tests and
/// separate universes can be unmade concurrently.
static SWEEPERS: std::sync::Mutex<Vec<(PathBuf, std::thread::JoinHandle<()>)>> =
    std::sync::Mutex::new(Vec::new());

/// Erase what is waiting, on a thread of its own, one sweeper per store.
///
/// Best effort by design: anything a process left behind by exiting mid-sweep
/// is picked up by the next one, and nothing still waiting is ever listed as a
/// God in the meantime.
fn erase_retired(store: &Path) {
    let waiting = retired_dir(store);
    if !waiting.is_dir() {
        return;
    }
    let Ok(mut sweepers) = SWEEPERS.lock() else {
        return;
    };
    sweepers.retain(|(_, handle)| !handle.is_finished());
    if sweepers
        .iter()
        .any(|(active, handle)| active == &waiting && !handle.is_finished())
    {
        // One already walking this store's trash will see what was just added.
        return;
    }
    let Ok(handle) = std::thread::Builder::new()
        .name("kaos-unmake".into())
        .spawn(move || {
            if let Ok(entries) = std::fs::read_dir(&waiting) {
                for entry in entries.filter_map(Result::ok) {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
            let _ = std::fs::remove_dir(&waiting);
        })
    else {
        return;
    };
    sweepers.push((retired_dir(store), handle));
}

/// Wait for the erasing an unmake started.
///
/// A window never calls this: it has frames to paint and the sweeper is why
/// they keep painting. A shell does, once, before it exits — otherwise the
/// process ends with the trees still on disk, waiting for whatever unmakes
/// next to clear them.
pub fn finish_unmaking() {
    let handles = SWEEPERS
        .lock()
        .map(|mut sweepers| {
            sweepers
                .drain(..)
                .map(|(_, handle)| handle)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for handle in handles {
        let _ = handle.join();
    }
}

/// The Universe's own directory, beside the Gods.
#[must_use]
pub fn universe_dir() -> PathBuf {
    universe_dir_in(&god_store())
}

/// The Universe belonging to a specific God store. Tests point both at a
/// scratch directory; nothing else needs this.
#[must_use]
pub fn universe_dir_in(store: &Path) -> PathBuf {
    store.join(".universe")
}

/// Cut every record that `god` belonged to a universe, in every multiverse.
///
/// Membership lives in a universe's `members.json`, so a God whose workspace is
/// gone would otherwise stay listed as belonging somewhere: `multiverses` and
/// `ls` keep counting a God that no longer exists, and `home_of` answers with a
/// universe holding nothing. The sweep goes across multiverses for the same
/// reason `place` does — one id is claimed in exactly one place, so it must be
/// let go of in all of them.
///
/// # Errors
///
/// Returns a message when a membership file cannot be written.
pub fn unplace(registry: &Registry, god: &str) -> Result<(), String> {
    unplace_many(registry, std::slice::from_ref(&god.to_string()))
}

/// Cut the records of many Gods in one walk of every multiverse.
///
/// What [`unplace`] does, for a batch. The walk is the expensive half — every
/// universe of every multiverse, each a file read — so it happens once for the
/// whole set rather than once per God, and each membership file is written at
/// most once.
///
/// # Errors
///
/// Returns a message when a membership file cannot be written.
pub fn unplace_many(registry: &Registry, gods: &[String]) -> Result<(), String> {
    let leaving: std::collections::BTreeSet<&str> = gods.iter().map(String::as_str).collect();
    if leaving.is_empty() {
        return Ok(());
    }
    let cut = |universe: &universes::Universe| -> Result<(), String> {
        let members = universe.members();
        let kept: Vec<String> = members
            .iter()
            .filter(|member| !leaving.contains(member.as_str()))
            .cloned()
            .collect();
        // Writing a file nothing left would make this a rewrite of every
        // universe's membership rather than a departure from some of them.
        if kept.len() == members.len() {
            return Ok(());
        }
        universe.set_members(&kept)
    };
    for universe in registry.all() {
        cut(&universe)?;
    }
    if let Ok((catalog, _)) = Catalog::around(&registry.root) {
        for multiverse in catalog.all() {
            if multiverse.root == registry.root {
                continue;
            }
            // Only the multiverses that are actually there: opening a registry
            // creates one, and a sweep that recreates a dissolved world leaves
            // an orphan no listing shows and no name can remove.
            if let Some(other) = multiverse.registry_where_it_exists() {
                for universe in other.all() {
                    cut(&universe)?;
                }
            }
        }
    }
    Ok(())
}

/// Move a God into a universe — and out of every universe in every other
/// multiverse.
///
/// The second half is what makes this a function rather than a call to
/// [`Registry::place`]. A registry can only expel a God from its own
/// universes, so placing one without the sweep leaves it a member of two
/// multiverses at once, and [`Catalog::home_of`] then answers with whichever
/// was catalogued first — which decides, silently, whose laws and whose memory
/// that God's beings read. Every surface that moves a God goes through here:
/// the `place` rite, the terminal, the window.
///
/// The sweep is best-effort. A registry sitting somewhere with no catalogue
/// above it — a test pointing straight at a scratch directory — still places
/// the God; there is simply no other multiverse for it to belong to.
///
/// # Errors
///
/// Returns a message when the placement or an expulsion cannot be written.
pub fn place(registry: &Registry, god: &str, universe: &Universe) -> Result<(), String> {
    registry.place(god, universe)?;
    if let Ok((catalog, here)) = Catalog::around(&registry.root) {
        catalog.claim(god, &here)?;
    }
    Ok(())
}

/// Milliseconds since the epoch, the stamp every Kaos surface writes.
#[must_use]
pub fn stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Write `contents` so a reader sees either the old file or the new one.
///
/// # Errors
///
/// Returns the message of the first filesystem operation that fails.
pub fn atomic_write(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // Readers, rite application and dispatch can write concurrently in one
    // process. Sharing a PID-only temporary file loses writes at rename.
    let (temporary, mut file) = loop {
        let temporary = path.with_extension(format!(
            "tmp{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    };
    let result = file.write_all(contents.as_bytes()).and_then(|()| {
        drop(file);
        std::fs::rename(&temporary, path)
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|error| error.to_string())
}

/// Append one already-newline-free line to a log, creating it if needed.
///
/// The line and its newline leave this process as one write, so an append is
/// atomic against every other appender of the same file: the handle is opened
/// `O_APPEND`, which makes each `write(2)` atomic *as a whole*, and there is
/// only one `write(2)` to be atomic. `writeln!` on a raw `File` is not that —
/// a format_args expansion issues the line and the `"\n"` as two calls, so a
/// concurrent appender can slip between them and fuse two rows into one line
/// with the next row's timestamp in the middle. This is the torn-write defect
/// behind chronicle rows of the wrong field count, and it is why the buffer is
/// built whole before the handle is touched: no formatting machinery sits
/// between `write_all` and the kernel.
///
/// # Errors
///
/// Returns the message of the first filesystem operation that fails.
pub fn append_line(path: &Path, line: &str) -> Result<(), String> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let mut buffer = String::with_capacity(line.len() + 1);
    buffer.push_str(line);
    buffer.push('\n');
    file.write_all(buffer.as_bytes())
        .map_err(|e| e.to_string())?;
    // A raw `File` keeps nothing back, so this flush is a no-op today; it
    // stands so the contract holds if the handle is ever a buffered writer.
    file.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod append_line_tests {
    //! What an append is, proved at the byte level: exactly `line + "\n"`,
    //! once per call, however many appenders contend for the file. The torn
    //! chronicle rows this guards against were two `write(2)`s — line, then
    //! newline — interleaved with another appender between them.

    use super::*;

    /// One file per test: the tests run in parallel and must not share one.
    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "kaos-append-line-{name}-{}-{}",
            std::process::id(),
            stamp()
        ));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn one_append_is_exactly_line_plus_newline() {
        let path = scratch("bytes");
        append_line(&path, "a\tb\tc").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"a\tb\tc\n");
        // The line never carries a newline of its own; the function adds the
        // one, and no second one — repeated appends make rows, not blanks.
        append_line(&path, "a\tb\tc").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"a\tb\tc\na\tb\tc\n");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn many_sequential_appends_stay_whole() {
        let path = scratch("repeat");
        for i in 0..500 {
            append_line(&path, &format!("{i}\tts\trow")).unwrap();
        }
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.is_empty());
        assert_eq!(bytes[bytes.len() - 1], b'\n');
        let text = String::from_utf8(bytes).unwrap();
        let rows: Vec<&str> = text.split('\n').collect();
        // Every split leaves a trailing empty piece, and nothing else empty:
        // a torn or doubled newline would show up as an empty row inside.
        assert_eq!(rows.last().copied(), Some(""));
        assert!(
            rows[..rows.len() - 1].iter().all(|row| !row.is_empty()),
            "an empty row means a torn or doubled write"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn concurrent_appends_do_not_tear() {
        let path = scratch("threads");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // One handle per thread, as the real appenders append: every kaos
        // process opens its own. Each thread writes many rows; if line and
        // newline can separate, some other thread's bytes land between them
        // and a line stops being one `\t`-row — or two rows fuse into one.
        let workers: Vec<std::thread::JoinHandle<()>> = (0..8)
            .map(|w| {
                let target = path.clone();
                std::thread::spawn(move || {
                    for i in 0..120 {
                        append_line(&target, &format!("w{w}\t{i}\trow\twith\tfields")).unwrap();
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let rows: Vec<&str> = text.split('\n').collect();
        assert_eq!(rows.last().copied(), Some(""));
        assert_eq!(
            rows.len() - 1,
            8 * 120,
            "every append is exactly one line: {text:?}"
        );
        for row in &rows[..rows.len() - 1] {
            assert_eq!(
                row.matches('\t').count(),
                4,
                "a fused or split row: {row:?}"
            );
            assert!(row.starts_with('w'), "an interleaved row: {row:?}");
        }
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod unmake_guard_tests {
    //! The one rule of unmaking, proved by tests that failed before the
    //! repair: a workspace somebody holds the lock on is not this process's
    //! to take, at the cast-time check or at the rename itself.

    use super::*;

    /// One store per test: the tests run in parallel and must not share a
    /// directory, or they race each other instead of the guard.
    fn unique_store(name: &str) -> PathBuf {
        let store = std::env::temp_dir().join(format!(
            "kaos-unmake-guard-{name}-{}-{}",
            std::process::id(),
            stamp()
        ));
        std::fs::create_dir_all(&store).unwrap();
        store
    }

    fn god_root(store: &Path, god: &str) -> PathBuf {
        let root = store.join(god);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("workspace.json"),
            serde_json::json!({"name": god, "beings": []}).to_string(),
        )
        .unwrap();
        root
    }

    /// A held lock refuses the whole unmake, and the workspace is still there
    /// after the refusal — nothing half-taken.
    #[test]
    fn a_locked_workspace_refuses_unmake_and_survives() {
        let store = unique_store("check");
        let root = god_root(&store, "victim");

        // Held from a second handle, the way a window holds it: this process
        // checks a path, not a shared handle, so the lock must be taken for
        // real.
        let window = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("workspace.lock"))
            .unwrap();
        window.try_lock().unwrap();

        let error = unmake_god(&store, "victim").unwrap_err();
        assert!(
            error.contains("open in a window"),
            "the refusal should name the window: {error}"
        );
        assert!(
            root.join("workspace.json").is_file(),
            "the workspace must survive the refusal"
        );
        drop(window);
        let _ = std::fs::remove_dir_all(&store);
    }

    /// The rename is guarded too, not just the check: taking the lock between
    /// the two must not let the workspace be renamed out from under its
    /// holder.
    #[test]
    fn the_rename_refuses_a_lock_taken_after_the_check() {
        let store = unique_store("rename");
        let root = god_root(&store, "victim");

        // The lock arrives after `refuse_open` has looked and let go — the
        // exact window the unguarded rename leaves open. `retire` is called
        // directly because that is the moment itself: `unmake_god` would be
        // stopped by the check and never reach the rename.
        let race = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("workspace.lock"))
            .unwrap();
        race.try_lock().unwrap();

        // Before the repair this test fails here: `retire` renames the
        // workspace out from under the held lock and answers success.
        let error = retire(&store, "victim").unwrap_err();
        assert!(
            error.contains("open in a window"),
            "the rename must refuse a lock taken after the check: {error}"
        );
        assert!(
            root.join("workspace.json").is_file(),
            "the workspace must survive the refusal"
        );

        // ... and once the holder lets go, the same unmake goes through.
        drop(race);
        unmake_god(&store, "victim").unwrap();
        assert!(!root.exists(), "an unmade God's directory is gone");

        let _ = std::fs::remove_dir_all(&store);
    }

    /// With nobody holding the lock, the ordinary path still works.
    #[test]
    fn an_unlocked_workspace_unmakes_cleanly() {
        let store = unique_store("clean");
        let root = god_root(&store, "victim");

        unmake_god(&store, "victim").unwrap();
        assert!(!root.exists(), "an unmade God's directory is gone");

        let _ = std::fs::remove_dir_all(&store);
    }
}
