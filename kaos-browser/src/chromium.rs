//! The browser Kaos brings, and why it is never the one you already have.
//!
//! # The rule
//!
//! **Kaos never launches the browser you use.** Not Chrome, not Brave, not
//! Edge, however convenient it would be that they are already installed. The
//! browser here is provisioned by Kaos, lives under `~/.kaos/browser`, and runs
//! on a profile that starts empty every time.
//!
//! This is not tidiness. Your browser profile holds the cookies and live
//! sessions for everything you are signed into — mail, bank, repositories, the
//! company wiki. An agent driving that profile is an agent authenticated as
//! you, everywhere, and no amount of care in the crawler makes that safe. It
//! would also quietly break the one promise this crate makes about the law:
//! that it reads what is public. A logged-in session reads what is yours, and
//! nothing downstream could tell the two apart.
//!
//! An isolated browser with a blank profile can only ever see what an anonymous
//! visitor sees. That is exactly the thing we want it to be able to see.
//!
//! # Where it comes from
//!
//! Official open-source Chromium snapshots, pinned per platform and downloaded
//! from the Chromium project's public snapshot bucket.
//!
//! Nothing is downloaded until a browser is actually needed, and nothing is
//! downloaded twice: the version is pinned, so a provisioned tree is either the
//! right one or absent.

use std::path::{Path, PathBuf};

/// Where Kaos keeps the browser it provisioned.
///
/// Beside the sigil library and the session store, because it is the same kind
/// of thing: state that belongs to Kaos rather than to any one project.
#[must_use]
pub fn root() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".kaos").join("browser")
}

/// An override for the provisioned browser, for a host that has already placed
/// one somewhere.
///
/// Deliberately NOT a way to point at your everyday Chrome. Nothing enforces
/// that — a path is a path — but the name says what it is for, and the crate
/// documentation says what it is not for.
pub const BINARY_ENV: &str = "KAOS_BROWSER_BINARY";

/// The publisher's index of current builds.
pub const RELEASES: &str = "https://commondatastorage.googleapis.com/chromium-browser-snapshots/";

/// Which build to fetch for this machine.
///
/// `None` on a platform the Chromium snapshot service does not publish for, which is a
/// real answer rather than a failure: the caller falls back to reading pages
/// over HTTP, which needs no browser at all.
#[must_use]
pub fn platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("Mac_Arm"),
        ("macos", "x86_64") => Some("Mac"),
        ("linux", "x86_64") => Some("Linux_x64"),
        _ => None,
    }
}

/// Browser archive kind. New sessions always choose `Full`; `Shell` remains so
/// an older provisioned tree can still be identified and removed safely.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Build {
    /// `chrome-headless-shell` — no window, and the one that can dump a DOM.
    Shell,
    /// Full open-source Chromium, used both headlessly and visibly.
    Full,
}

impl Build {
    /// The build a stance requires.
    #[must_use]
    pub const fn for_visibility(visible: bool) -> Self {
        let _ = visible;
        Self::Full
    }

    /// The archive's name stem, which is also the directory it unpacks into.
    #[must_use]
    pub const fn stem(self) -> &'static str {
        match self {
            Self::Shell => "chrome-headless-shell",
            Self::Full => "chromium",
        }
    }

    /// One word, for a message.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Shell => "headless shell",
            Self::Full => "Chromium browser",
        }
    }
}

/// Where the executable sits inside an unpacked download, per platform.
///
/// The archive's shape is the publisher's, not ours, so this is a fact about
/// their layout rather than a choice. It is written down in one place because
/// getting it wrong produces "browser not found" on a tree that downloaded
/// perfectly.
#[must_use]
pub fn executable_within(build: Build, platform: &str) -> PathBuf {
    let stem = build.stem();
    match (build, platform) {
        (Build::Full, "Mac_Arm" | "Mac") => PathBuf::from("chrome-mac")
            .join("Chromium.app")
            .join("Contents")
            .join("MacOS")
            .join("Chromium"),
        (Build::Full, "Linux_x64") => PathBuf::from("chrome-linux").join("chrome"),
        (Build::Full, _) => PathBuf::from("chromium"),
        (Build::Shell, _) => PathBuf::from(stem),
    }
}

#[must_use]
pub fn snapshot_revision(platform: &str) -> Option<&'static str> {
    match platform {
        "Mac_Arm" => Some("1680266"),
        "Mac" => Some("1680264"),
        "Linux_x64" => Some("1680263"),
        _ => None,
    }
}

/// A provisioned build for one pinned version, if it is already unpacked.
#[must_use]
pub fn installed(build: Build, version: &str) -> Option<PathBuf> {
    let platform = platform()?;
    let path = root()
        .join(version)
        .join(executable_within(build, platform));
    path.is_file().then_some(path)
}

/// The binary to launch, without provisioning anything.
///
/// Checks the explicit override first, then what has already been unpacked.
/// Answers `None` when a download would be needed — deciding to spend a hundred
/// megabytes is the caller's business, not a lookup's.
#[must_use]
pub fn found(build: Build, version: &str) -> Option<PathBuf> {
    if let Some(named) = std::env::var_os(BINARY_ENV).map(PathBuf::from) {
        if named.is_file() {
            return Some(named);
        }
    }
    installed(build, version)
}

/// A profile directory for one browsing session.
///
/// Fresh every time, under the run's own scratch, and removed when the session
/// ends. A profile that survived would accumulate cookies across runs, and a
/// crawler that remembers who it was last time is no longer the anonymous
/// visitor this crate promises to be.
#[must_use]
pub fn session_profile(scratch: &Path, id: u64) -> PathBuf {
    scratch.join(format!("profile-{id}"))
}

/// Why a browser could not be made available.
///
/// Text rather than a taxonomy, matching [`crate`]'s other errors: every one of
/// these ends up in front of a model as something to reason about, and a
/// sentence reads better than a variant name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvisionError(pub String);

impl std::fmt::Display for ProvisionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProvisionError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole point of the crate's browser rule. A test rather than a
    /// comment because the convenient mistake — "Chrome is right there" — is
    /// one somebody will make later with the best intentions.
    #[test]
    fn the_provisioned_root_is_kaos_own_and_not_a_system_install() {
        let root = root();
        let shown = root.display().to_string();
        assert!(shown.ends_with(".kaos/browser"), "{shown}");
        for theirs in [
            "/Applications/Google Chrome.app",
            "/Applications/Brave Browser.app",
            "/usr/bin/google-chrome",
        ] {
            assert!(
                !shown.starts_with(theirs),
                "would launch the user's {theirs}"
            );
        }
    }

    /// A pinned version is either present or absent — never "close enough".
    /// Two versions must not share a directory, or an upgrade would launch a
    /// half-replaced tree.
    #[test]
    fn each_version_is_provisioned_under_its_own_name() {
        let a = root().join("151.0.7922.77");
        let b = root().join("152.0.1.0");
        assert_ne!(a, b);
        assert!(a.starts_with(root()) && b.starts_with(root()));
    }

    /// The executable's place inside the archive is the publisher's layout, and
    /// getting it wrong looks like a failed download rather than a wrong path.
    #[test]
    fn the_executable_is_looked_for_where_each_platform_puts_it() {
        let mac = executable_within(Build::Full, "Mac_Arm");
        assert!(mac.to_string_lossy().contains("Chromium.app"));
        assert!(mac.to_string_lossy().ends_with("Chromium"));
        assert!(executable_within(Build::Full, "Linux_x64").ends_with("chrome"));
    }

    /// Headless and watched sessions differ only in launch flags.
    #[test]
    fn headless_and_watched_sessions_use_full_chromium() {
        assert_eq!(Build::for_visibility(false), Build::Full);
        assert_eq!(Build::for_visibility(true), Build::Full);
    }

    /// Two builds must never unpack over each other.
    #[test]
    fn the_two_builds_live_in_separate_directories() {
        let shell = executable_within(Build::Shell, "linux64");
        let full = executable_within(Build::Full, "linux64");
        assert_ne!(
            shell.components().next(),
            full.components().next(),
            "the builds share a directory"
        );
    }

    /// An unsupported platform is an ordinary answer: the caller reads pages
    /// over HTTP instead, which needs no browser.
    #[test]
    fn an_unpublished_platform_is_an_answer_rather_than_a_failure() {
        // Whatever this machine is, the question must not panic, and a
        // supported one must name a build the publisher actually ships.
        if let Some(platform) = platform() {
            assert!(["Mac_Arm", "Mac", "Linux_x64"].contains(&platform));
        }
    }

    /// Two sessions never share a profile, or one run's cookies become
    /// another's.
    #[test]
    fn every_session_gets_its_own_blank_profile() {
        let scratch = Path::new("/tmp/kaos-test");
        assert_ne!(session_profile(scratch, 1), session_profile(scratch, 2));
        assert!(session_profile(scratch, 1).starts_with(scratch));
    }
}
