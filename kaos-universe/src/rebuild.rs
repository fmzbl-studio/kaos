//! Kaos rebuilding itself: compile the source tree it was built from and put
//! the result where the running binary lives.
//!
//! Everything long-lived already follows a new binary on its own — the
//! universe host and Abraxas's scheduler hand over once it settles (see
//! [`crate::build`]), the Telegram bot moves when idle, and every Abraxas turn
//! is a fresh `kaos abraxas --worker` started from the path on disk. What was
//! missing was the step before: Abraxas could hear that a being changed Kaos's
//! code, but nothing it could run made that change live. `kaos rebuild` is
//! that step, and it never leaves a broken binary in place: the build must
//! finish and the new binary must answer `--version` before the old one is
//! swapped out, by an atomic rename, with a copy kept at `<path>.previous`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The cargo to build with, for a test or an unusual toolchain.
pub const CARGO_ENV: &str = "KAOS_CARGO";

/// The source tree to build, over the one this binary was built from.
pub const SOURCE_ENV: &str = "KAOS_SOURCE";

/// How long the new binary has to answer `--version`.
const SMOKE: Duration = Duration::from_secs(60);

/// One rebuild: what to compile, with which features, and where it goes.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The workspace root: the directory holding the `kaos` package's
    /// `Cargo.toml`.
    pub source: PathBuf,
    /// The running build's Cargo features, so a rebuild never drops one
    /// (a build without `telegram` would silently end the bot).
    pub features: Vec<String>,
    /// The binary to replace.
    pub install: PathBuf,
}

impl Plan {
    /// A plan over `source` (unless [`SOURCE_ENV`] names another tree) that
    /// replaces the binary this process runs from.
    ///
    /// # Errors
    ///
    /// When the source tree is not Kaos's, or the running binary has no path.
    pub fn new(source: &Path, features: &[&str]) -> Result<Self, String> {
        let source = std::env::var_os(SOURCE_ENV)
            .map(PathBuf::from)
            .unwrap_or_else(|| source.to_path_buf());
        let manifest = std::fs::read_to_string(source.join("Cargo.toml"))
            .map_err(|error| format!("no Kaos source tree at {}: {error}", source.display()))?;
        if !manifest.contains("name = \"kaos\"") {
            return Err(format!(
                "{} is not the Kaos source tree (its Cargo.toml has no kaos package)",
                source.display()
            ));
        }
        let install = crate::build::Build::running()
            .map(|build| build.path().to_path_buf())
            .ok_or("this process cannot name its own binary")?;
        Ok(Self {
            source,
            features: features
                .iter()
                .map(|feature| (*feature).to_string())
                .collect(),
            install,
        })
    }

    /// Where cargo leaves the release binary.
    #[must_use]
    pub fn built(&self) -> PathBuf {
        std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.source.join("target"))
            .join("release")
            .join(format!("kaos{}", std::env::consts::EXE_SUFFIX))
    }

    /// The lock that keeps two rebuilds from installing over each other.
    fn lock_path(&self) -> PathBuf {
        let name = self
            .install
            .file_name()
            .map_or_else(|| "kaos".into(), |name| name.to_string_lossy().into_owned());
        self.install.with_file_name(format!(".{name}.rebuild.lock"))
    }

    /// The cargo command line, for the record.
    #[must_use]
    pub fn command(&self) -> Vec<String> {
        vec![
            "build".into(),
            "--release".into(),
            "--bin".into(),
            "kaos".into(),
            "--no-default-features".into(),
            "--features".into(),
            self.features.join(","),
            "--manifest-path".into(),
            self.source
                .join("Cargo.toml")
                .to_string_lossy()
                .into_owned(),
        ]
    }
}

/// The cargo that builds: [`CARGO_ENV`], else rustup's beside the home
/// directory, else whatever `cargo` the PATH finds.
fn cargo() -> PathBuf {
    if let Some(cargo) = std::env::var_os(CARGO_ENV) {
        return PathBuf::from(cargo);
    }
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".cargo/bin/cargo"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("cargo"))
}

/// Held while one rebuild runs; a lock left by a process that is gone is
/// taken over.
struct Lock(PathBuf);

impl Lock {
    fn take(path: &Path) -> Result<Self, String> {
        for _ in 0..2 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
            {
                Ok(mut file) => {
                    use std::io::Write;
                    let _ = write!(file, "{}", std::process::id());
                    return Ok(Self(path.to_path_buf()));
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let holder = std::fs::read_to_string(path)
                        .ok()
                        .and_then(|pid| pid.trim().parse::<u32>().ok());
                    match holder {
                        Some(pid) if kaos_core::processes::pid_alive(pid) => {
                            return Err(format!(
                                "a rebuild is already running (pid {pid}); wait for it to install"
                            ));
                        }
                        _ => {
                            let _ = std::fs::remove_file(path);
                        }
                    }
                }
                Err(error) => return Err(format!("cannot lock {}: {error}", path.display())),
            }
        }
        Err(format!("cannot lock {}", path.display()))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Build and install. `say` hears each stage; cargo's own output goes to
/// this process's stderr. On success, the line that says what is live.
///
/// # Errors
///
/// A failed build, a binary that does not run, or an install that cannot be
/// written. In every case the installed binary is the one that was there.
pub fn run(plan: &Plan, mut say: impl FnMut(&str)) -> Result<String, String> {
    let _lock = Lock::take(&plan.lock_path())?;
    let cargo = cargo();
    say(&format!(
        "building {} with features [{}]",
        plan.source.display(),
        plan.features.join(",")
    ));
    let began = Instant::now();
    let status = Command::new(&cargo)
        .args(plan.command())
        .current_dir(&plan.source)
        .stdin(Stdio::null())
        .status()
        .map_err(|error| format!("cannot run {}: {error}", cargo.display()))?;
    if !status.success() {
        return Err(format!(
            "the build failed ({status}); {} is unchanged — the compiler's errors are above",
            plan.install.display()
        ));
    }
    say(&format!("built in {}s", began.elapsed().as_secs()));
    let built = plan.built();
    let version = smoke(&built)?;
    install(&built, &plan.install)?;
    Ok(format!(
        "installed {version} at {} (the old binary is at {}); the universe host, Abraxas's \
         scheduler and the Telegram bot move to it on their own, and every Abraxas turn from \
         now on runs it",
        plan.install.display(),
        previous(&plan.install).display()
    ))
}

/// What `binary --version` answers, if it answers in time and succeeds.
fn smoke(binary: &Path) -> Result<String, String> {
    let mut child = Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            format!(
                "the new binary {} does not start: {error}",
                binary.display()
            )
        })?;
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if began.elapsed() >= SMOKE {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "the new binary did not answer --version in {}s; nothing was installed",
                SMOKE.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    if !status.success() {
        let mut err = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut err);
        }
        return Err(format!(
            "the new binary fails --version ({status}): {}; nothing was installed",
            err.trim()
        ));
    }
    let version = out.lines().next().unwrap_or_default().trim();
    Ok(if version.is_empty() {
        "the new build".into()
    } else {
        version.to_string()
    })
}

/// Where the replaced binary is kept.
#[must_use]
pub fn previous(install: &Path) -> PathBuf {
    let mut name = install.as_os_str().to_os_string();
    name.push(".previous");
    PathBuf::from(name)
}

/// Copy `built` over `install` without a moment where `install` is missing
/// or half-written: the copy lands beside it and is renamed into place. A
/// process running the old binary keeps its image; the rename only changes
/// what the path names.
fn install(built: &Path, install: &Path) -> Result<(), String> {
    let staged = {
        let mut name = install.as_os_str().to_os_string();
        name.push(format!(".new-{}", std::process::id()));
        PathBuf::from(name)
    };
    std::fs::copy(built, &staged)
        .map_err(|error| format!("cannot stage {}: {error}", staged.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
    }
    if install.is_file() {
        if let Err(error) = std::fs::copy(install, previous(install)) {
            let _ = std::fs::remove_file(&staged);
            return Err(format!(
                "cannot keep the old binary: {error}; nothing was installed"
            ));
        }
    }
    std::fs::rename(&staged, install).map_err(|error| {
        let _ = std::fs::remove_file(&staged);
        format!("cannot install {}: {error}", install.display())
    })
}

/// Tell Abraxas how a background rebuild ended, and leave it its next move.
///
/// The outcome goes to its inbox for the person to see: a failure as a
/// block, a success as an update. The work left for after the rebuild —
/// `then` — becomes a durable one-time Abraxas run, which its scheduler
/// starts even with every window closed, from the new binary: that is how
/// Abraxas rebuilds itself and carries on alone. A sovereign Abraxas is woken
/// by a failed build even with nothing left in `then`, to get it fixed.
///
/// # Errors
///
/// When the catalogue cannot be opened or written, or the run cannot be
/// scheduled.
pub fn report(
    outcome: &Result<String, String>,
    then: &[String],
    executable: &Path,
    cwd: &Path,
) -> Result<String, String> {
    let catalog = crate::multiverse::Catalog::open()?;
    let multiverse = catalog.open_one();
    let universe = multiverse
        .registry()
        .map(|registry| registry.active().id)
        .unwrap_or_default();
    let (kind, text) = match outcome {
        Err(why) => ("blocked", format!("kaos rebuild failed: {why}")),
        Ok(done) => ("update", format!("kaos rebuild: {done}.")),
    };
    crate::upward::post(
        &catalog.root,
        "kaos",
        "kaos rebuild",
        &multiverse.id,
        &universe,
        kind,
        &text,
    )?;
    let sessions = crate::root::Root::active().sessions();
    let sovereign = crate::abraxas::sovereign::granted(&catalog.root);
    match follow_up(&sessions, outcome, then, sovereign, executable, cwd)? {
        Some(id) => {
            crate::abraxas::schedule::ensure_host(&sessions, executable)?;
            Ok(format!("{text} Abraxas carries on in run {id}."))
        }
        None => Ok(text),
    }
}

/// The run that carries Abraxas on after a rebuild, scheduled in `sessions`;
/// `None` when nothing is left for it to do.
fn follow_up(
    sessions: &Path,
    outcome: &Result<String, String>,
    then: &[String],
    sovereign: bool,
    executable: &Path,
    cwd: &Path,
) -> Result<Option<String>, String> {
    let then: Vec<&str> = then
        .iter()
        .map(|step| step.trim())
        .filter(|step| !step.is_empty())
        .collect();
    let rest = then
        .iter()
        .map(|step| format!("\n- {step}"))
        .collect::<String>();
    let note = match outcome {
        Ok(_) if then.is_empty() => return Ok(None),
        Ok(done) => format!(
            "kaos rebuild {done}. This run is the new build. Carry on with what you left for \
             after the rebuild, checking the change first:{rest}"
        ),
        Err(_) if then.is_empty() && !sovereign => return Ok(None),
        Err(why) => format!(
            "kaos rebuild failed and the old build is still installed: {why}\n\
             Charge a being with the compiler errors; once it reports the fix, run \
             `kaos rebuild` again, passing on with --then what is still left:{}",
            if rest.is_empty() {
                "\n- nothing else".to_string()
            } else {
                rest
            }
        ),
    };
    let context = crate::abraxas::schedule::context_here(executable, cwd)?;
    crate::abraxas::schedule::create(
        sessions,
        &context,
        &note,
        crate::abraxas::schedule::Options::default(),
    )
    .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kaos-rebuild-{name}-{}", crate::stamp()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn script(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_a_binary_that_runs_replaces_the_installed_one() {
        let dir = scratch("install");
        let installed = dir.join("kaos");
        script(&installed, "echo kaos old");
        // A binary that fails --version is never installed.
        let broken = dir.join("broken");
        script(&broken, "echo nope >&2; exit 3");
        let refused = smoke(&broken).unwrap_err();
        assert!(
            refused.contains("nothing was installed") && refused.contains("nope"),
            "{refused}"
        );
        // One that answers goes in by rename, and the old one is kept.
        let good = dir.join("good");
        script(&good, "echo kaos 9.9.9");
        assert_eq!(smoke(&good).unwrap(), "kaos 9.9.9");
        install(&good, &installed).unwrap();
        assert!(std::fs::read_to_string(&installed)
            .unwrap()
            .contains("kaos 9.9.9"));
        assert!(std::fs::read_to_string(previous(&installed))
            .unwrap()
            .contains("kaos old"));
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            4,
            "no staged copy is left behind"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_is_left_for_after_the_rebuild_becomes_a_durable_run_on_the_new_build() {
        let project = scratch("then");
        let root = crate::root::Root::Project(project.clone());
        root.scoped(|| {
            let sessions = root.sessions();
            std::fs::create_dir_all(&sessions).unwrap();
            let new = project.join("kaos-new");
            let then = vec!["verify the send fix live".to_string(), "  ".to_string()];
            let installed: Result<String, String> = Ok("installed kaos 0.0.2".into());
            // Nothing left and nothing broken: no run.
            assert_eq!(
                follow_up(&sessions, &installed, &[], false, &new, &project).unwrap(),
                None
            );
            // Work left: one run, now, from the new binary, carrying it.
            let id = follow_up(&sessions, &installed, &then, false, &new, &project)
                .unwrap()
                .unwrap();
            let job = crate::abraxas::schedule::get(&sessions, &id).unwrap();
            let note = job["note"].as_str().unwrap();
            assert!(
                note.contains("This run is the new build")
                    && note.contains("- verify the send fix live"),
                "{note}"
            );
            assert!(job["every_ms"].is_null() && job["next_at"].as_u64() <= Some(crate::stamp()));
            assert_eq!(
                job["context"]["executable"].as_str(),
                Some(new.to_str().unwrap())
            );
            // A failed build with work left wakes Abraxas to get it fixed, and
            // hands the work on; unattended (sovereign) it wakes even with none.
            let failed: Result<String, String> = Err("the build failed".into());
            let id = follow_up(&sessions, &failed, &then, false, &new, &project)
                .unwrap()
                .unwrap();
            let note = crate::abraxas::schedule::get(&sessions, &id).unwrap()["note"]
                .as_str()
                .unwrap()
                .to_string();
            assert!(
                note.contains("Charge a being with the compiler errors")
                    && note.contains("verify the send fix"),
                "{note}"
            );
            assert_eq!(
                follow_up(&sessions, &failed, &[], false, &new, &project).unwrap(),
                None
            );
            assert!(follow_up(&sessions, &failed, &[], true, &new, &project)
                .unwrap()
                .is_some());
        });
        let _ = std::fs::remove_dir_all(project);
    }

    #[test]
    fn the_plan_keeps_every_feature_and_refuses_a_foreign_tree() {
        let dir = scratch("plan");
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"other\"\n").unwrap();
        let foreign = Plan::new(&dir, &["tui"]).unwrap_err();
        assert!(foreign.contains("not the Kaos source tree"), "{foreign}");
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"kaos\"\n").unwrap();
        let plan = Plan::new(&dir, &["tui", "api", "telegram", "visual", "browser"]).unwrap();
        let command = plan.command().join(" ");
        assert!(
            command.contains("--no-default-features --features tui,api,telegram,visual,browser"),
            "{command}"
        );
        assert!(plan
            .lock_path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(".rebuild.lock"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_build_leaves_the_installed_binary_alone() {
        let dir = scratch("failed");
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"kaos\"\n").unwrap();
        let installed = dir.join("kaos");
        script(&installed, "echo kaos old");
        let cargo = dir.join("cargo");
        script(
            &cargo,
            "echo 'error[E0425]: cannot find value' >&2; exit 101",
        );
        let plan = Plan {
            source: dir.clone(),
            features: vec!["tui".into()],
            install: installed.clone(),
        };
        // Only this test reads KAOS_CARGO.
        std::env::set_var(CARGO_ENV, &cargo);
        let failed = run(&plan, |_| {});
        std::env::remove_var(CARGO_ENV);
        let failed = failed.unwrap_err();
        assert!(
            failed.contains("the build failed") && failed.contains("unchanged"),
            "{failed}"
        );
        assert!(std::fs::read_to_string(&installed)
            .unwrap()
            .contains("kaos old"));
        assert!(!previous(&installed).exists());
        assert!(!plan.lock_path().exists(), "the lock is released");
        let _ = std::fs::remove_dir_all(dir);
    }
}
