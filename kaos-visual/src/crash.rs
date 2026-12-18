//! When the window closes by itself, it says why — in a file.
//!
//! A panic on the window's thread, or a native fault inside a system library
//! the app opens while running (the audio, the speech engines), ends the
//! process with whatever it printed going to the terminal it was started
//! from, which is usually gone or scrolled away. So both are also written to
//! `~/.kaos/crash.log`:
//!
//! - a **panic**: the message, the thread, where, and a backtrace;
//! - a **fatal signal** (segfault, bus error, abort, illegal instruction,
//!   arithmetic fault): which one, and the native backtrace glibc can give
//!   from inside the handler. The process then dies exactly as it would have.
//!
//! Only what is async-signal-safe runs in the signal handler: the log is
//! opened once, here, and the handler only writes to it.

use std::io::Write;
use std::path::PathBuf;

/// Where crashes are written.
#[must_use]
pub(crate) fn log_path() -> PathBuf {
    if let Some(root) = std::env::var_os("KAOS_DIAGNOSTICS_DIR") {
        return PathBuf::from(root).join("crash.log");
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".kaos")
        .join("crash.log")
}

/// Record panics and fatal signals from now on.
pub(crate) fn install() {
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let previous = std::panic::take_hook();
    let panic_path = path.clone();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let record = format!(
            "\n=== panic · {} · thread {:?} · pid {}\n{info}\n{}\n",
            stamp(),
            thread.name().unwrap_or("unnamed"),
            std::process::id(),
            std::backtrace::Backtrace::force_capture()
        );
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&panic_path)
        {
            let _ = file.write_all(record.as_bytes());
        }
        previous(info);
    }));
    #[cfg(target_os = "linux")]
    signals::install(&path);
    #[cfg(target_os = "linux")]
    signals::watch(path);
}

/// The last moment the window finished a frame, in milliseconds since the
/// epoch; 0 until the first.
static HEARTBEAT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Seconds without a frame before the window counts as stuck.
const STUCK: u64 = 4;

/// Mark a frame. Called at the top of every frame on the window's thread.
pub(crate) fn heartbeat() {
    HEARTBEAT.store(now_ms(), std::sync::atomic::Ordering::Relaxed);
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn stamp() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("unix {seconds}")
}

#[cfg(target_os = "linux")]
mod signals {
    use std::ffi::{c_int, c_void, CString};
    use std::sync::atomic::{AtomicI32, Ordering};

    extern "C" {
        fn gettid() -> c_int;
        fn getpid() -> c_int;
        fn tgkill(tgid: c_int, tid: c_int, sig: c_int) -> c_int;
        fn open(path: *const std::ffi::c_char, flags: c_int, mode: c_int) -> c_int;
        fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        fn signal(signum: c_int, handler: usize) -> usize;
        fn raise(signum: c_int) -> c_int;
        fn backtrace(buffer: *mut *mut c_void, size: c_int) -> c_int;
        fn backtrace_symbols_fd(buffer: *const *mut c_void, size: c_int, fd: c_int);
    }

    const SIGILL: c_int = 4;
    const SIGABRT: c_int = 6;
    const SIGBUS: c_int = 7;
    const SIGFPE: c_int = 8;
    const SIGSEGV: c_int = 11;
    // A lost/replaced diagnostic handler must never terminate the app. SIGURG
    // defaults to ignore; the previous SIGUSR2 default was process termination.
    const SNAPSHOT: c_int = libc::SIGURG;
    const SIG_DFL: usize = 0;
    const O_WRONLY: c_int = 0o1;
    const O_CREAT: c_int = 0o100;
    const O_APPEND: c_int = 0o2000;

    /// The log, opened before anything can go wrong.
    static LOG: AtomicI32 = AtomicI32::new(-1);

    pub(super) fn install(path: &std::path::Path) {
        let Ok(c) = CString::new(path.as_os_str().as_encoded_bytes()) else {
            return;
        };
        // SAFETY: a valid C string; a negative result is simply no log.
        let fd = unsafe { open(c.as_ptr(), O_WRONLY | O_CREAT | O_APPEND, 0o644) };
        if fd < 0 {
            return;
        }
        LOG.store(fd, Ordering::Relaxed);
        for sig in [SIGSEGV, SIGBUS, SIGABRT, SIGILL, SIGFPE] {
            // SAFETY: `fatal` is an `extern "C" fn(c_int)`, what signal wants.
            unsafe { signal(sig, fatal as extern "C" fn(c_int) as usize) };
        }
    }

    /// The window's thread: the one `install` was called on.
    static WINDOW: AtomicI32 = AtomicI32::new(0);

    /// Watch the heartbeat. A window that finishes no frame for [`STUCK`]
    /// seconds is asked — by a signal to its own thread — to write where it
    /// is, so a freeze says which call it is waiting in. When frames resume,
    /// how long it lasted is written too.
    pub(super) fn watch(path: std::path::PathBuf) {
        use std::io::Write;
        // SAFETY: gettid has no preconditions.
        WINDOW.store(unsafe { gettid() }, Ordering::Relaxed);
        // glibc loads its unwinder on the first backtrace, which allocates:
        // done now, so the handler never does it.
        let mut warm = [std::ptr::null_mut::<c_void>(); 1];
        // SAFETY: a one-frame buffer.
        unsafe { backtrace(warm.as_mut_ptr(), 1) };
        // SAFETY: `stuck` is an `extern "C" fn(c_int)`.
        unsafe { signal(SNAPSHOT, stuck as extern "C" fn(c_int) as usize) };
        let _ = std::thread::Builder::new()
            .name("window-watchdog".into())
            .spawn(move || {
                let mut stalled_since: Option<u64> = None;
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    let beat = super::HEARTBEAT.load(Ordering::Relaxed);
                    if beat == 0 {
                        continue;
                    }
                    let now = super::now_ms();
                    let behind = now.saturating_sub(beat) / 1000;
                    let log = || {
                        std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&path)
                    };
                    match stalled_since {
                        None if behind >= super::STUCK => {
                            stalled_since = Some(beat);
                            if let Ok(mut file) = log() {
                                let exe = std::fs::read_link("/proc/self/exe")
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default();
                                let _ = writeln!(
                                    file,
                                    "\n=== the window has finished no frame for {behind}s · {} · pid {} · {exe}\n(symbolise with: addr2line -f -C -e {exe} <+0x offsets below>)",
                                    super::stamp(),
                                    std::process::id()
                                );
                            }
                            request_snapshot();
                        }
                        Some(since) if beat != since => {
                            stalled_since = None;
                            if let Ok(mut file) = log() {
                                let _ = writeln!(
                                    file,
                                    "=== the window answered again after {}s",
                                    beat.saturating_sub(since) / 1000
                                );
                            }
                        }
                        _ => {}
                    }
                }
            });
    }

    fn request_snapshot() {
        // Native libraries may install their own handlers after the window
        // opens. Only deliver a diagnostic to a handler we still own.
        let mut action = std::mem::MaybeUninit::<libc::sigaction>::uninit();
        // SAFETY: null queries the action without changing it; output is valid
        // only on success. WINDOW is a thread ID captured in this process.
        unsafe {
            if libc::sigaction(SNAPSHOT, std::ptr::null(), action.as_mut_ptr()) == 0
                && action.assume_init().sa_sigaction == stuck as extern "C" fn(c_int) as usize
            {
                tgkill(getpid(), WINDOW.load(Ordering::Relaxed), SNAPSHOT);
            }
        }
    }

    /// Runs on the window's thread when it is stuck: where it is, and nothing
    /// that could itself wait (only write and glibc's backtrace).
    extern "C" fn stuck(_: c_int) {
        let fd = LOG.load(Ordering::Relaxed);
        if fd < 0 {
            return;
        }
        say(fd, b"=== where the window thread is stuck:\n");
        let mut frames = [std::ptr::null_mut::<c_void>(); 64];
        // SAFETY: the buffer holds 64 frames.
        unsafe {
            let count = backtrace(frames.as_mut_ptr(), 64);
            backtrace_symbols_fd(frames.as_ptr(), count, fd);
        }
    }

    fn say(fd: c_int, text: &[u8]) {
        // SAFETY: write(2) is async-signal-safe; the buffer outlives the call.
        unsafe { write(fd, text.as_ptr().cast(), text.len()) };
    }

    extern "C" fn fatal(sig: c_int) {
        let fd = LOG.load(Ordering::Relaxed);
        if fd >= 0 {
            let name: &[u8] = match sig {
                SIGSEGV => b"segmentation fault (SIGSEGV)",
                SIGBUS => b"bus error (SIGBUS)",
                SIGABRT => b"abort (SIGABRT)",
                SIGILL => b"illegal instruction (SIGILL)",
                SIGFPE => b"arithmetic fault (SIGFPE)",
                _ => b"fatal signal",
            };
            say(fd, b"\n=== fatal signal: ");
            say(fd, name);
            say(fd, b" \xc2\xb7 native backtrace:\n");
            let mut frames = [std::ptr::null_mut::<c_void>(); 64];
            // SAFETY: the buffer holds 64 frames; glibc fills at most that.
            unsafe {
                let count = backtrace(frames.as_mut_ptr(), 64);
                backtrace_symbols_fd(frames.as_ptr(), count, fd);
            }
        }
        // Die as the signal would have: default action, raised again.
        // SAFETY: restoring the default disposition and re-raising.
        unsafe {
            signal(sig, SIG_DFL);
            raise(sig);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn watchdog_diagnostics_survive_a_replaced_handler() {
            const CHILD: &str = "KAOS_WATCHDOG_HANDLER_TEST";
            if std::env::var_os(CHILD).is_some() {
                WINDOW.store(unsafe { gettid() }, Ordering::Relaxed);
                unsafe { signal(SNAPSHOT, stuck as extern "C" fn(c_int) as usize) };
                request_snapshot();
                request_snapshot();
                unsafe { signal(SNAPSHOT, SIG_DFL) };
                request_snapshot();
                // Even if replacement raced the check, the default diagnostic
                // signal is harmless. SIGUSR2 would terminate the process.
                unsafe { raise(SNAPSHOT) };
                return;
            }
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "crash::signals::tests::watchdog_diagnostics_survive_a_replaced_handler",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(
                status.success(),
                "diagnostics must not close the window: {status}"
            );
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// Not a test by itself: the body a child process runs to crash on
    /// purpose, when `probe_crashes` asks it to.
    /// Tells a child copy of this test binary how to crash.
    const PROBE: &str = "KAOS_CRASH_PROBE";

    #[test]
    fn probe() {
        let Ok(how) = std::env::var(PROBE) else {
            return;
        };
        super::install();
        match how.as_str() {
            // SAFETY: deliberately not — the fault is the point.
            "segv" => unsafe { std::ptr::null_mut::<i32>().write_volatile(1) },
            // A window that stops answering: one frame, then a long wait.
            "stuck" => {
                super::heartbeat();
                std::thread::sleep(std::time::Duration::from_secs(7));
                super::heartbeat();
                std::thread::sleep(std::time::Duration::from_millis(1500));
            }
            _ => panic!("probe panic on purpose"),
        }
    }

    /// A crash of either kind leaves its reason in the log, and the process
    /// still dies of it.
    #[test]
    fn probe_crashes() {
        let home = std::env::temp_dir().join(format!("kaos-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        for how in ["segv", "panic"] {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "crash::tests::probe",
                    "--exact",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env(PROBE, how)
                .env("KAOS_DIAGNOSTICS_DIR", &home)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(!status.success(), "{how}: the probe crashed");
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "crash::tests::probe",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(PROBE, "stuck")
            .env("KAOS_DIAGNOSTICS_DIR", &home)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "a stuck window is reported, not killed");
        let log = std::fs::read_to_string(home.join("crash.log")).unwrap();
        assert!(log.contains("finished no frame"), "{log}");
        assert!(log.contains("where the window thread is stuck"), "{log}");
        assert!(log.contains("answered again"), "{log}");
        assert!(log.contains("segmentation fault (SIGSEGV)"), "{log}");
        assert!(log.contains("probe panic on purpose"), "{log}");
        assert!(log.contains("=== panic"), "{log}");
        let _ = std::fs::remove_dir_all(&home);
    }
}
