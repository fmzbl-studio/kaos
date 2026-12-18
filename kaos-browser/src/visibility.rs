//! Whether you watch the browser work, or only read what it found.
//!
//! The same navigation either way. The only difference is whether a window
//! opens — which sounds cosmetic and is not, because it is the difference
//! between an agent whose browsing you can audit and one whose browsing you
//! take on trust.
//!
//! # Why this is a question and not a setting
//!
//! A setting is answered once, by whoever installed the thing, and then never
//! again. This gets asked where it can still change the answer — at the moment
//! a run that will browse is about to start — because the reason to watch is
//! never "always" or "never". It is "I do not yet trust what this one is about
//! to do", and that is a fact about a particular run.
//!
//! There is still a stored default, because being asked the same question forty
//! times in an afternoon is its own kind of unusable. The default is what the
//! prompt starts on, not a replacement for it.
//!
//! # Why headless is the default
//!
//! A visible window steals focus, cannot run over ssh or in CI, and on a fan-out
//! opens one window per branch. Headless is what works everywhere; visible is
//! what you turn on deliberately, to look.

/// The setting that supplies the default answer.
///
/// Read through [`crate::config`] rather than the environment directly, so a
/// `/config` edit and an export mean the same thing here as everywhere else.
pub const VISIBLE_ENV: &str = "KAOS_BROWSER_VISIBLE";

/// Whether a browser opens a window you can watch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Visibility {
    /// No window. The page is fetched, read, and discarded.
    #[default]
    Headless,
    /// A real window, so the navigation can be watched as it happens.
    Visible,
}

impl Visibility {
    /// The stance named in configuration, or headless when nothing is named.
    #[must_use]
    pub fn configured() -> Self {
        Self::from_flag(crate::config::enabled(VISIBLE_ENV))
    }

    /// The stance a boolean answer selects.
    #[must_use]
    pub const fn from_flag(visible: bool) -> Self {
        if visible {
            Self::Visible
        } else {
            Self::Headless
        }
    }

    /// Whether a window opens.
    #[must_use]
    pub const fn visible(self) -> bool {
        matches!(self, Self::Visible)
    }

    /// One word, for a status line or a run record.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Headless => "headless",
            Self::Visible => "visible",
        }
    }

    /// The other one. What a toggle key does.
    #[must_use]
    pub const fn flipped(self) -> Self {
        match self {
            Self::Headless => Self::Visible,
            Self::Visible => Self::Headless,
        }
    }

    /// The Chromium flag this stance launches with.
    ///
    /// `--headless=new` rather than the original mode: the old one is a
    /// different browser internally, and pages that render in one have been
    /// known not to render in the other. Watching a window that behaves unlike
    /// the headless run it is standing in for would defeat the point of
    /// watching.
    ///
    /// Visible passes nothing at all, because the absence of the flag IS the
    /// window. Returning an empty slice rather than an `Option` keeps the
    /// caller's argument assembly one shape.
    #[must_use]
    pub const fn flags(self) -> &'static [&'static str] {
        match self {
            Self::Headless => &["--headless=new"],
            Self::Visible => &[],
        }
    }

    /// The question to put to a person, and what answering it means.
    ///
    /// Held here rather than written into each frontend, so the terminal and
    /// the visual editor cannot drift into asking the same thing two ways.
    pub const PROMPT: &'static str =
        "Watch the browser work? A window opens and you see every page as it is read. \
         Headless reads the same pages with no window.";
}

/// What one run decided, and whether that decision was made or inherited.
///
/// The distinction is worth keeping: a run that was ASKED and answered headless
/// is a different record from one that was never asked, even though the browser
/// launches identically. The first is a person's decision and the second is a
/// default, and a log that cannot tell them apart cannot answer "did anyone
/// look at this?".
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Choice {
    /// The stance the browser will launch with.
    pub visibility: Visibility,
    /// Whether a person actually answered, rather than the default standing in.
    pub asked: bool,
}

impl Choice {
    /// A stance a person chose.
    #[must_use]
    pub const fn answered(visibility: Visibility) -> Self {
        Self {
            visibility,
            asked: true,
        }
    }

    /// The configured default, with nobody asked.
    #[must_use]
    pub fn inherited() -> Self {
        Self {
            visibility: Visibility::configured(),
            asked: false,
        }
    }

    /// One line for a run record.
    #[must_use]
    pub fn note(self) -> String {
        format!(
            "browser {} · {}",
            self.visibility.label(),
            if self.asked { "chosen" } else { "default" }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_is_the_default_because_it_is_what_works_everywhere() {
        assert_eq!(Visibility::default(), Visibility::Headless);
        assert!(!Visibility::default().visible());
        assert_eq!(Visibility::from_flag(false), Visibility::Headless);
        assert_eq!(Visibility::from_flag(true), Visibility::Visible);
    }

    /// The toggle has to be an involution or a key that flips it twice would
    /// not put you back where you started.
    #[test]
    fn flipping_twice_is_where_you_began() {
        for stance in [Visibility::Headless, Visibility::Visible] {
            assert_eq!(stance.flipped().flipped(), stance);
            assert_ne!(stance.flipped(), stance);
        }
    }

    /// The window IS the absence of the flag. A visible launch that still
    /// passed `--headless` would open nothing and look like a bug in the
    /// toggle rather than in the flags.
    #[test]
    fn only_headless_passes_a_headless_flag() {
        assert_eq!(Visibility::Headless.flags(), &["--headless=new"]);
        assert!(Visibility::Visible.flags().is_empty());
        assert!(!Visibility::Headless.flags().is_empty());
    }

    /// A record must be able to say whether anyone actually looked.
    #[test]
    fn a_record_distinguishes_a_decision_from_a_default() {
        let chosen = Choice::answered(Visibility::Headless);
        assert!(chosen.asked);
        assert_eq!(chosen.note(), "browser headless · chosen");

        let watched = Choice::answered(Visibility::Visible);
        assert_eq!(watched.note(), "browser visible · chosen");

        // Same browser as `chosen` above, different record.
        assert_eq!(chosen.visibility, Visibility::Headless);
    }

    #[test]
    fn the_question_says_what_each_answer_does() {
        assert!(Visibility::PROMPT.contains("window"));
        assert!(Visibility::PROMPT.contains("Headless"));
    }
}
