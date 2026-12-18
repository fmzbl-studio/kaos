//! Settings, read the way the rest of Kaos reads them.
//!
//! A tiny re-implementation rather than a dependency on `kaos-core`, because
//! this crate is compiled optionally and pulling the whole core in for two
//! lookups would make an optional feature cost more than the thing it enables.
//! The rule is the one `kaos_core::config::enabled` uses, and the tests below
//! state it so the two cannot drift.

use std::path::PathBuf;

/// The file both crates read.
#[must_use]
pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".kaos").join("config")
}

/// Read a boolean setting: the environment wins, then the file.
///
/// The environment is consulted first so a single run can be launched watched
/// without editing a file, and so a parent that exported the stance reaches the
/// children it spawns.
#[must_use]
pub fn enabled(key: &str) -> bool {
    let value = std::env::var(key).ok().or_else(|| value(key));
    value.as_deref().is_some_and(truthy)
}

/// Read a string setting from the config file.
#[must_use]
pub fn value(key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path()).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, found)) = line.split_once('=') else {
            continue;
        };
        if name.trim() == key {
            return Some(found.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// `1`, `true`, `yes`, `on` — anything else, including empty, is off.
#[must_use]
pub fn truthy(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// The value to export to a child for a given stance.
///
/// Always export, never conditionally set — the pattern
/// `kaos_core::chaos` uses and for the same reason: a child launched with the
/// stance off must be launched with `0`, not with the variable absent, or a
/// parent that had it on leaks the stance downward.
#[must_use]
pub const fn export(on: bool) -> &'static str {
    if on {
        "1"
    } else {
        "0"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same truth table as the rest of Kaos. If these ever disagree, one
    /// surface would show a toggle as on while another launched it off.
    #[test]
    fn the_truth_table_matches_the_rest_of_kaos() {
        assert!(truthy("1"));
        assert!(truthy("true"));
        assert!(truthy("YES"));
        assert!(truthy(" on "));
        assert!(!truthy("0"));
        assert!(!truthy(""));
        assert!(!truthy("off"));
        assert!(!truthy("maybe"));
        assert!(truthy(export(true)));
        assert!(!truthy(export(false)));
    }

    #[test]
    fn the_config_file_is_the_one_kaos_already_writes() {
        assert!(path().display().to_string().ends_with(".kaos/config"));
    }
}
