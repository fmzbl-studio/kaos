//! What a conversation is allowed to do — asked once, before it starts.
//!
//! Every other stance in Kaos is a thing you can change your mind about
//! afterwards. This one is not: by the time a command has run, it has run, and
//! `rm -rf` does not care that the reader would have said no. So authority is
//! settled BEFORE the first turn rather than at the boundary where it would
//! first be exercised, which is also the only moment a person can weigh it
//! without a half-finished piece of work leaning on the answer.
//!
//! # Three levels, because the tool has three
//!
//! The Claude CLI already distinguishes them, and Kaos was collapsing them into
//! a boolean:
//!
//! | level | what it may do | how it is spelled |
//! |---|---|---|
//! | [`Authority::Answer`] | nothing but reply | `--tools "" --permission-mode dontAsk` |
//! | [`Authority::Edits`] | read and change files | `--permission-mode acceptEdits` |
//! | [`Authority::Commands`] | run commands, `sudo` included | `--dangerously-skip-permissions` |
//!
//! The older boolean, `KAOS_ALLOW_TOOLS`, carried only the last two, and its `0` meant *edits* — so
//! a person who had granted nothing was still handing over their filesystem.
//! There was no way to ask for an answer and only an answer, which is what most
//! conversations actually are.
//!
//! # Why the middle rung is not "safe"
//!
//! It is safer, and that is a different word. A mind that may write files may
//! write a file that something else runs later; the difference between the
//! middle and the top is how long the gap is, not whether one exists. The modal
//! says so, because a permission dialog that oversells its own guarantee is how
//! people learn to click through them.

/// The name a child reads its authority from.
pub const ENV: &str = "KAOS_AUTHORITY";

/// The older boolean, still honoured so a script or a config that set it keeps
/// working. It cannot express [`Authority::Answer`], which is the whole reason
/// this exists.
pub const LEGACY_ENV: &str = "KAOS_ALLOW_TOOLS";

/// What a conversation may do.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub enum Authority {
    /// Reply, and nothing else. No files, no commands, no tools at all.
    ///
    /// The default, and deliberately: a stance that costs nothing to grant
    /// later should not be the one a person is opted into silently.
    #[default]
    Answer,
    /// Read and change files in the working directory. Commands still refused.
    Edits,
    /// Everything, `sudo` included. Nothing will stop it and nothing will ask.
    Commands,
}

impl Authority {
    /// Every level, weakest first — the order a modal offers them in.
    pub const ALL: &'static [Authority] =
        &[Authority::Answer, Authority::Edits, Authority::Commands];

    /// The word it is written as.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Authority::Answer => "answer",
            Authority::Edits => "edits",
            Authority::Commands => "commands",
        }
    }

    /// What a person is choosing, in the fewest words that are still true.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Authority::Answer => "Answer only",
            Authority::Edits => "Read and change files",
            Authority::Commands => "Run commands too",
        }
    }

    /// What it actually grants, stated as a consequence rather than a feature.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Authority::Answer => {
                "It can read what you paste and reply. It cannot open your files, \
                 change anything, or run a command. Nothing it says can alter this \
                 machine."
            }
            Authority::Edits => {
                "It can read and write files under the working directory. It cannot \
                 run commands — but a file it writes may be run by something else \
                 later, so this is safer rather than safe."
            }
            Authority::Commands => {
                "It can run any command it decides to, including `sudo`, `rm`, \
                 network calls, and anything that installs or deletes. Nothing will \
                 ask you first. Grant this only in a directory you could lose."
            }
        }
    }

    /// The value a child is given.
    #[must_use]
    pub const fn export(self) -> &'static str {
        self.label()
    }

    /// The level a word names, if it names one.
    #[must_use]
    pub fn parse(word: &str) -> Option<Authority> {
        match word.trim().to_ascii_lowercase().as_str() {
            "answer" | "none" | "reply" => Some(Authority::Answer),
            "edits" | "files" | "edit" => Some(Authority::Edits),
            "commands" | "shell" | "all" | "yolo" => Some(Authority::Commands),
            _ => None,
        }
    }

    /// What this process was granted.
    ///
    /// The explicit name first; then the legacy boolean, whose `1` was the top
    /// rung and whose `0` meant edits — which is what it granted, whatever it
    /// looked like it was denying. A child launched by something that names
    /// neither gets [`Authority::Answer`], because a process that was told
    /// nothing was granted nothing.
    #[must_use]
    pub fn from_env() -> Authority {
        if let Some(named) = std::env::var(ENV).ok().and_then(|raw| Self::parse(&raw)) {
            return named;
        }
        match std::env::var(LEGACY_ENV).as_deref() {
            Ok("1" | "true" | "yes") => Authority::Commands,
            Ok(_) => Authority::Edits,
            Err(_) => Authority::Answer,
        }
    }

    /// The legacy boolean this level corresponds to, for the parts of the tree
    /// that still read it.
    #[must_use]
    pub const fn legacy(self) -> &'static str {
        match self {
            Authority::Answer | Authority::Edits => "0",
            Authority::Commands => "1",
        }
    }

    /// May it act on the world at all?
    #[must_use]
    pub const fn may_act(self) -> bool {
        !matches!(self, Authority::Answer)
    }
}

impl std::fmt::Display for Authority {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_are_ordered_weakest_first() {
        assert_eq!(
            Authority::ALL,
            &[Authority::Answer, Authority::Edits, Authority::Commands]
        );
        assert!(Authority::Answer < Authority::Edits);
        assert!(Authority::Edits < Authority::Commands);
    }

    #[test]
    fn every_level_round_trips_through_its_own_word() {
        for level in Authority::ALL {
            assert_eq!(Authority::parse(level.export()), Some(*level));
            assert_eq!(Authority::parse(&level.to_string()), Some(*level));
        }
        assert_eq!(Authority::parse("nonsense"), None);
    }

    /// The old boolean's `0` granted file edits while reading as a refusal.
    /// It still means what it always meant — but it can no longer be the only
    /// thing a person is offered.
    #[test]
    fn the_legacy_boolean_still_means_what_it_meant() {
        assert_eq!(Authority::Commands.legacy(), "1");
        assert_eq!(Authority::Edits.legacy(), "0");
        assert_eq!(Authority::Answer.legacy(), "0");
    }

    #[test]
    fn nothing_granted_is_nothing_allowed() {
        assert_eq!(Authority::default(), Authority::Answer);
        assert!(!Authority::Answer.may_act());
        assert!(Authority::Edits.may_act());
        assert!(Authority::Commands.may_act());
    }

    /// Every level says what it costs you, and the top one says the words that
    /// matter.
    #[test]
    fn each_level_states_its_consequence() {
        assert!(Authority::Commands.hint().contains("sudo"));
        assert!(Authority::Answer.hint().contains("cannot"));
        assert!(
            Authority::Edits.hint().contains("safer rather than safe"),
            "the middle rung must not oversell itself"
        );
    }
}
