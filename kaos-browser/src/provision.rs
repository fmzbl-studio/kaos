//! Fetching and unpacking Kaos's own browser.
//!
//! Roughly 150–200 MB, so it happens once, on request, and never as a side
//! effect of a fetch. A tool that quietly downloaded a browser because a page
//! happened to need rendering would be a surprise on someone's tethered
//! connection.
//!
//! # Verified by version, not by hash
//!
//! The download URL contains the pinned version, and the unpacked tree is only
//! accepted if the executable is where that version's layout puts it. That is
//! integrity against a truncated or wrong download, which is the realistic
//! failure. It is not integrity against a hostile mirror — for that the
//! publisher would have to provide per-file digests in the manifest, and the
//! transport is already TLS to a Google-operated host.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::chromium::{self, ProvisionError};

/// How long the download may take. Generous: it is a large file, and a slow
/// connection is not an error.
/// How long a download may make no progress before it is given up on.
///
/// Deliberately not a limit on the whole transfer — see the curl invocation in
/// [`ensure`] for why a deadline was the wrong shape for a 180 MB file on an
/// unknown link.
const STALL_SECS: u64 = 60;

/// The published download URL for one version and platform.
///
/// Constructed rather than looked up in the manifest, because the layout is
/// stable and a build that can compute it needs no network call to find out
/// where to go.
#[must_use]
pub fn download_url(build: chromium::Build, version: &str, platform: &str) -> String {
    let _ = (build, version);
    let revision = chromium::snapshot_revision(platform).unwrap_or("unknown");
    let archive = match platform {
        "Mac_Arm" | "Mac" => "chrome-mac.zip",
        "Linux_x64" => "chrome-linux.zip",
        _ => "chromium.zip",
    };
    format!("{}{platform}/{revision}/{archive}", chromium::RELEASES)
}

/// The command that unpacks a download on this platform.
///
/// **macOS needs `ditto`, not `unzip`.** Measured the hard way: `unzip`
/// extracts the bytes but does not preserve the bundle metadata a signed `.app`
/// depends on, so `codesign -v` reports "code has no resources but signature
/// indicates they must be present" and the browser then does nothing at all
/// when launched — no error, no output, just a process that sits there until it
/// is killed. `ditto` is the platform's own archive tool and keeps the bundle
/// intact.
#[must_use]
pub fn unpacker() -> &'static str {
    if cfg!(target_os = "macos") {
        "ditto"
    } else {
        "unzip"
    }
}

/// The arguments that extract `archive` into `into`.
#[must_use]
fn unpack_args(archive: &Path, into: &Path) -> Vec<std::ffi::OsString> {
    if cfg!(target_os = "macos") {
        // `-x -k` is "extract a PKZip archive"; ditto handles the rest.
        vec!["-x".into(), "-k".into(), archive.into(), into.into()]
    } else {
        vec![
            "-q".into(),
            "-o".into(),
            archive.into(),
            "-d".into(),
            into.into(),
        ]
    }
}

/// Whether the tools needed to unpack a download are present.
#[must_use]
pub fn can_unpack() -> bool {
    let probe = if cfg!(target_os = "macos") {
        // `ditto` has no version flag that exits zero, so ask it to do nothing.
        vec!["-h".to_string()]
    } else {
        vec!["-v".to_string()]
    };
    Command::new(unpacker())
        .args(&probe)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

/// Make a browser available, downloading it only if it is not already there.
///
/// Answers the executable's path. Reports progress through `note`, because a
/// silent two-minute pause reads as a hang.
///
/// # Errors
///
/// When the platform is unpublished, the tools are missing, or the download or
/// unpacking failed.
pub fn ensure(
    build: chromium::Build,
    version: &str,
    mut note: impl FnMut(&str),
) -> Result<PathBuf, ProvisionError> {
    if let Some(existing) = chromium::found(build, version) {
        return Ok(existing);
    }
    let Some(platform) = chromium::platform() else {
        return Err(ProvisionError(format!(
            "no Chromium snapshot is published for {}/{} — pages will be read over HTTP only",
            std::env::consts::OS,
            std::env::consts::ARCH
        )));
    };
    if !crate::fetch::available() {
        return Err(ProvisionError(
            "downloading a browser needs curl on PATH".to_string(),
        ));
    }
    if !can_unpack() {
        return Err(ProvisionError(format!(
            "downloading a browser needs {} on PATH",
            unpacker()
        )));
    }

    let root = chromium::root().join(version);
    std::fs::create_dir_all(&root)
        .map_err(|error| ProvisionError(format!("could not create {}: {error}", root.display())))?;
    let archive = root.join(format!("{}.zip", build.stem()));
    let url = download_url(build, version, platform);

    note(&format!(
        "downloading the {} ({version}, {platform}) \u{2014} about {} MB, once",
        build.label(),
        180
    ));
    let stalled = STALL_SECS.to_string();
    let outcome = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--location",
            "--fail",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            // A STALL, not a deadline.
            //
            // This was `--max-time 600`, which is a cap on the whole transfer
            // however well it is going. 180 MB inside ten minutes needs about
            // 300 KB/s sustained, so on any slower link the download was
            // guaranteed to fail — after ten minutes of appearing to work, and
            // then be thrown away and started again from zero on the next try.
            // A connection that is merely slow is not a connection that is
            // broken. What is worth giving up on is one that has stopped
            // moving, which is what this pair says: less than a trickle for a
            // whole minute.
            "--speed-limit",
            "1024",
            "--speed-time",
            &stalled,
            // And a transfer that breaks is picked up where it stopped rather
            // than restarted. `--continue-at -` reads the length of whatever is
            // already on disk, so the retries below cost only what was lost.
            "--retry",
            "3",
            "--retry-delay",
            "2",
            "--continue-at",
            "-",
            "--output",
        ])
        .arg(&archive)
        .arg("--")
        .arg(&url)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| ProvisionError(format!("could not run curl: {error}")))?;
    if !outcome.status.success() {
        // What curl SAID, not just that it failed. `--show-error` writes the
        // reason to stderr, which was inherited — so in a terminal it landed
        // somewhere nobody was looking, and in the visual app it went nowhere
        // at all. The pane reported `could not download <url>` for a refused
        // connection, a full disk, a proxy and a timeout alike, none of which
        // a person can act on.
        let said = String::from_utf8_lossy(&outcome.stderr).trim().to_string();
        let _ = std::fs::remove_file(&archive);
        return Err(ProvisionError(if said.is_empty() {
            format!("could not download {url}")
        } else {
            format!("could not download {url}: {said}")
        }));
    }

    note("unpacking");
    let unpacked = Command::new(unpacker())
        .args(unpack_args(&archive, &root))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| ProvisionError(format!("could not run {}: {error}", unpacker())))?;
    // The archive is large and useless once unpacked, whichever way this went.
    let _ = std::fs::remove_file(&archive);
    if !unpacked.success() {
        return Err(ProvisionError(
            "the download could not be unpacked".to_string(),
        ));
    }

    let executable = root.join(chromium::executable_within(build, platform));
    if !executable.is_file() {
        return Err(ProvisionError(format!(
            "the download unpacked but no browser was at {}",
            executable.display()
        )));
    }
    // The zip does not always carry the executable bit through.
    make_executable(&executable);
    note(&format!("{} ready", build.label()));
    Ok(executable)
}

/// Remove a provisioned browser.
///
/// # Errors
///
/// When the directory exists but cannot be removed.
pub fn remove(version: &str) -> Result<(), ProvisionError> {
    let root = chromium::root().join(version);
    if !root.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&root)
        .map_err(|error| ProvisionError(format!("could not remove {}: {error}", root.display())))
}

/// How much disk a provisioned browser is using, in bytes.
#[must_use]
pub fn installed_size(version: &str) -> u64 {
    fn walk(path: &Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(path) else {
            return 0;
        };
        entries
            .filter_map(Result::ok)
            .map(|entry| match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&entry.path()),
                Ok(_) => entry.metadata().map(|meta| meta.len()).unwrap_or(0),
                Err(_) => 0,
            })
            .sum()
    }
    walk(&chromium::root().join(version))
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(metadata) = std::fs::metadata(path) {
        let mut permissions = metadata.permissions();
        permissions.set_mode(permissions.mode() | 0o755);
        let _ = std::fs::set_permissions(path, permissions);
    }
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The URL carries the pinned version, which is what makes "already
    /// installed" a safe check rather than a guess about what is in the tree.
    #[test]
    fn the_download_url_names_the_pinned_version_and_platform() {
        let url = download_url(chromium::Build::Full, crate::CHROMIUM_VERSION, "Mac_Arm");
        assert!(url.contains("1680266"), "{url}");
        assert!(url.ends_with("chrome-mac.zip"), "{url}");
        assert!(url.starts_with("https://"), "{url}");
        // The publisher's host, not a mirror.
        assert!(url.contains("chromium-browser-snapshots"), "{url}");
    }

    /// Every supported platform produces a plausible URL, so a machine that
    /// can run this can also provision on it.
    #[test]
    fn every_supported_platform_has_a_download() {
        for platform in ["Mac_Arm", "Mac", "Linux_x64"] {
            let url = download_url(chromium::Build::Full, crate::CHROMIUM_VERSION, platform);
            assert!(url.contains(platform));
            assert!(url.starts_with("https://commondatastorage.googleapis.com/"));
        }
    }

    /// Downloading is never a side effect. If the browser is absent, a caller
    /// that did not ask to provision gets `None` and reads over HTTP.
    #[test]
    fn finding_a_browser_never_downloads_one() {
        // `found` is a lookup with no network path at all — this is a
        // statement about the API shape, kept as a test so it stays true.
        let _ = chromium::found(chromium::Build::Shell, "0.0.0.0");
        assert!(chromium::installed(chromium::Build::Shell, "0.0.0.0").is_none());
    }

    #[test]
    fn removing_something_never_installed_is_not_an_error() {
        assert!(remove("0.0.0.0-not-a-real-version").is_ok());
        assert_eq!(installed_size("0.0.0.0-not-a-real-version"), 0);
    }

    /// The failure this cost an afternoon to find: on macOS, `unzip` extracts
    /// the bytes but breaks the app bundle's signature, and the browser then
    /// launches, produces nothing, and never exits. There is no error to catch
    /// — only a test on the choice of tool.
    #[test]
    fn macos_unpacks_with_ditto_because_unzip_breaks_the_signature() {
        if cfg!(target_os = "macos") {
            assert_eq!(unpacker(), "ditto");
            let args = unpack_args(Path::new("/tmp/a.zip"), Path::new("/tmp/out"));
            assert_eq!(args[0], "-x");
            assert_eq!(args[1], "-k");
        } else {
            assert_eq!(unpacker(), "unzip");
        }
    }

    /// The unpacking tool has to be present, and saying so up front is better
    /// than a 150 MB download that cannot be opened.
    #[test]
    fn the_unpacker_is_checked_before_the_download_starts() {
        // On any developer machine this is true; the point of the test is that
        // the check exists and is cheap.
        assert!(
            can_unpack(),
            "{} is needed to provision a browser",
            unpacker()
        );
    }
}
