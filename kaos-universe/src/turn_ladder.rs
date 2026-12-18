//! The turn timeout ladder: how long one dispatched turn may hold its God.
//!
//! The conductor's own clock (`turn_budget`) is soft: reaching it asks the
//! mind to finish, and a turn stuck inside a model call or a tool never hears
//! it. Observed 2026-10-09 00:32Z: a manager turn hung twenty minutes holding
//! its God while twenty queued items waited, and only a person's restart got
//! the court moving. The ladder is the hard wall behind the soft clock. Every
//! turn gets a ceiling by what kind of turn it is — a watcher's look and a
//! manager's routine hand-out are short, a review and a build are long — and
//! a turn still running at its ceiling is evicted by the host: the God stops
//! waiting on it, its claimed charge goes back to the head of the queue, the
//! being reads idle and the timeout is recorded (see
//! [`crate::delivery_dispatch`]).
//!
//! The same kinds pick the mind: watchers and routine turns run on the cheap
//! tier when one is bound and the being is not attuned to a mind of its own.

use std::path::Path;
use std::time::Duration;

/// What kind of work a turn is, for its ceiling and its tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnKind {
    /// A being that keeps watch: a vigil, a watcher, a warden, a monitor.
    Watcher,
    /// A manager handing out work, or any turn that only answers letters and
    /// reports.
    Routine,
    /// A reviewer, critic, auditor or verifier.
    Review,
    /// Everything else: the turns that make things.
    Build,
}

/// What a turn past its soft clock is still given before the hard wall, so a
/// mind told to finish has time to.
pub const GRACE: Duration = Duration::from_secs(120);

impl TurnKind {
    /// Classify a turn from its being and its charge. A being that watches is
    /// a watcher whatever it is told; one that leads others is routine; a
    /// turn that is nothing but correspondence is routine; a reviewer
    /// reviews; the rest build.
    #[must_use]
    pub fn of(name: &str, task: &str, manages: bool, vigil: bool, message: &str) -> Self {
        let named = format!("{name} {task}").to_lowercase();
        let any = |words: &[&str]| words.iter().any(|word| named.contains(word));
        // A peer's letter or a worker's report; the person's or Abraxas's
        // word is a charge, not correspondence.
        let head = message.trim_start();
        let correspondence = head.starts_with("REPORT FROM ")
            || head.starts_with("MESSAGE from ")
                && !head.starts_with("MESSAGE from the person")
                && !head.starts_with("MESSAGE from Abraxas");
        if vigil || any(&["watch", "warden", "sentinel", "monitor", "vigil"]) {
            Self::Watcher
        } else if manages || correspondence {
            Self::Routine
        } else if any(&[
            "review",
            "critic",
            "audit",
            "verif",
            "adversary",
            "inspector",
        ]) {
            Self::Review
        } else {
            Self::Build
        }
    }

    /// The word the dispatch log and the environment use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Watcher => "watcher",
            Self::Routine => "routine",
            Self::Review => "review",
            Self::Build => "build",
        }
    }

    /// The ceiling when nothing pins one.
    #[must_use]
    pub fn default_ceiling(self) -> Duration {
        Duration::from_secs(match self {
            Self::Watcher => 5 * 60,
            Self::Routine => 10 * 60,
            Self::Review => 30 * 60,
            Self::Build => 45 * 60,
        })
    }

    /// Whether this kind runs on the cheap tier.
    #[must_use]
    pub fn cheap(self) -> bool {
        matches!(self, Self::Watcher | Self::Routine)
    }

    /// The setting that pins this kind's ceiling, in seconds.
    #[must_use]
    pub fn setting(self) -> String {
        format!("KAOS_HOST_CEILING_{}_S", self.name().to_uppercase())
    }
}

/// The hard wall for a `kind` turn in the God at `god_root`: the God's own
/// `turn_ceiling_s` in its workspace, else the kind's setting
/// (`KAOS_HOST_CEILING_BUILD_S` and its siblings), else the kind's default —
/// never less than the soft clock `soft` the conductor was given plus
/// [`GRACE`], so a turn told to finish may.
#[must_use]
pub fn ceiling(god_root: &Path, kind: TurnKind, soft: Option<Duration>) -> Duration {
    let pinned = std::fs::read_to_string(god_root.join("workspace.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|state| state["turn_ceiling_s"].as_u64())
        .filter(|seconds| *seconds > 0)
        .or_else(|| kaos_core::config::positive_number(&kind.setting()));
    match pinned {
        Some(seconds) => Duration::from_secs(seconds),
        None => kind
            .default_ceiling()
            .max(soft.map_or(Duration::ZERO, |soft| soft + GRACE)),
    }
}

/// The cheap mind watchers and routine turns run on, when one is bound:
/// `KAOS_HOST_CHEAP_MODEL`, else an explicit `KAOS_CHAOS_CHEAP` binding. An
/// unbound cheap role falls back to the everyday mind, which is no tier at
/// all, so that is `None`.
#[must_use]
pub fn cheap_model() -> Option<String> {
    let set = |key: &str| {
        std::env::var(key)
            .ok()
            .or_else(|| kaos_core::config::value(key))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty() && !value.to_lowercase().starts_with("chaos:"))
    };
    set("KAOS_HOST_CHEAP_MODEL").or_else(|| set("KAOS_CHAOS_CHEAP"))
}

/// The mind a `kind` turn runs on: the being's `own` attunement when it has
/// one — a person's choice — else the `cheap` tier for a watcher or a
/// routine turn when one is bound, else what it would inherit.
#[must_use]
pub fn mind(
    kind: TurnKind,
    own: &str,
    cheap: Option<String>,
    inherited: impl FnOnce() -> String,
) -> String {
    if !own.trim().is_empty() {
        return own.to_string();
    }
    match cheap.filter(|_| kind.cheap()) {
        Some(cheap) => cheap,
        None => inherited(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_climb_the_ladder_by_kind() {
        assert_eq!(
            TurnKind::of("Suite Watcher", "", false, false, "run it"),
            TurnKind::Watcher
        );
        assert_eq!(
            TurnKind::of("Budget Warden", "", false, false, "check"),
            TurnKind::Watcher
        );
        assert_eq!(
            TurnKind::of("Scribe", "", false, true, "look"),
            TurnKind::Watcher
        );
        assert_eq!(
            TurnKind::of("Proposal Review", "", true, false, "go"),
            TurnKind::Routine
        );
        assert_eq!(
            TurnKind::of("Fixer", "", false, false, "MESSAGE from Peer/Peer.\nhello"),
            TurnKind::Routine
        );
        assert_eq!(
            TurnKind::of("Critic", "", false, false, "look at this"),
            TurnKind::Review
        );
        assert_eq!(
            TurnKind::of("Maker", "Build it", false, false, "fix the bug"),
            TurnKind::Build
        );
        assert!(TurnKind::Watcher.default_ceiling() < TurnKind::Routine.default_ceiling());
        assert!(TurnKind::Routine.default_ceiling() < TurnKind::Review.default_ceiling());
        assert!(TurnKind::Review.default_ceiling() < TurnKind::Build.default_ceiling());
        assert!(TurnKind::Watcher.cheap() && TurnKind::Routine.cheap());
        assert!(!TurnKind::Review.cheap() && !TurnKind::Build.cheap());
    }

    #[test]
    fn a_pin_wins_and_the_default_never_undercuts_the_soft_clock() {
        let root = std::env::temp_dir().join(format!("kaos-ladder-{}", crate::stamp()));
        std::fs::create_dir_all(&root).unwrap();
        let soft = Some(Duration::from_secs(3600));
        if std::env::var_os(TurnKind::Routine.setting()).is_none() {
            assert_eq!(
                ceiling(&root, TurnKind::Routine, soft),
                Duration::from_secs(3600) + GRACE,
                "a long soft clock keeps its grace"
            );
            assert_eq!(
                ceiling(&root, TurnKind::Routine, None),
                TurnKind::Routine.default_ceiling()
            );
        }
        std::fs::write(root.join("workspace.json"), r#"{"turn_ceiling_s":7}"#).unwrap();
        assert_eq!(
            ceiling(&root, TurnKind::Build, soft),
            Duration::from_secs(7)
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn watchers_and_routine_turns_take_the_cheap_tier_unless_attuned() {
        let cheap = || Some("openrouter:cheap".to_string());
        let lord = || "openrouter:lord".to_string();
        assert_eq!(
            mind(TurnKind::Watcher, "", cheap(), lord),
            "openrouter:cheap"
        );
        assert_eq!(
            mind(TurnKind::Routine, "", cheap(), lord),
            "openrouter:cheap"
        );
        assert_eq!(mind(TurnKind::Build, "", cheap(), lord), "openrouter:lord");
        assert_eq!(
            mind(TurnKind::Watcher, "codex:own", cheap(), lord),
            "codex:own"
        );
        assert_eq!(mind(TurnKind::Watcher, "", None, lord), "openrouter:lord");
    }
}
