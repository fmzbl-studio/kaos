//! How hard a reasoning model is asked to think — the effort ladder.
//!
//! This was a boolean, and a boolean is what a reasoning model does not have.
//! Ollama's `think` option takes `false`, `true`, or one of `low`, `medium`,
//! `high`, `max`, and it validates the value server-side:
//!
//! ```text
//! invalid think value: "wombat" (must be "high", "medium", "low", "max", true, or false)
//! ```
//!
//! The level matters because reasoning and answering share one token budget.
//! There is no split to divide between them — ollama reports a single
//! `eval_count` for the pair, and `num_predict` caps them together — so the only
//! way to leave more room for the answer is to ask for less deliberation. A
//! model that spends its whole window on a monologue and never answers is not
//! short of permission to continue; it is thinking too hard for the space it has.
//!
//! Kept in core, beside [`crate::run_model`]'s enums and for the same reason: a
//! frontend, a run request and a sampling struct all carry this, and a boolean
//! in three places is how three interfaces come to disagree about what "on"
//! meant.
//!
//! [`Think::On`] is deliberately distinct from [`Think::High`]. `true` asks for
//! the model's own default effort, which is not necessarily any named level, and
//! keeping it separate is what makes `KAOS_THINK = true` put exactly the byte it
//! always put on the wire.

/// How much deliberation to ask for, in the order ollama names them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Think {
    /// No reasoning. The default: measured on terse question-answering,
    /// suppression is right more often than not.
    #[default]
    Off,
    /// Reasoning at whatever effort the model itself defaults to — the wire
    /// value `true`, and what a plain `KAOS_THINK = true` has always sent.
    On,
    Low,
    Medium,
    High,
    Max,
}

impl Think {
    /// Every level, in ladder order, for a settings list to enumerate.
    pub const ALL: &'static [Think] = &[
        Think::Off,
        Think::On,
        Think::Low,
        Think::Medium,
        Think::High,
        Think::Max,
    ];

    /// The written form, which is also the configuration value and the label a
    /// settings interface shows.
    pub const fn label(self) -> &'static str {
        match self {
            Think::Off => "off",
            Think::On => "on",
            Think::Low => "low",
            Think::Medium => "medium",
            Think::High => "high",
            Think::Max => "max",
        }
    }

    /// Whether any reasoning was asked for.
    pub const fn enabled(self) -> bool {
        !matches!(self, Think::Off)
    }

    /// The named effort, when one was named.
    ///
    /// `None` for [`Think::Off`] and [`Think::On`], whose wire form is a boolean
    /// rather than a level — which is what keeps a plain `true` request
    /// byte-identical to what it was before levels existed, and keeps a server
    /// too old to know the level vocabulary working for everyone who never
    /// asked for one.
    pub const fn level(self) -> Option<&'static str> {
        match self {
            Think::Low => Some("low"),
            Think::Medium => Some("medium"),
            Think::High => Some("high"),
            Think::Max => Some("max"),
            Think::Off | Think::On => None,
        }
    }

    /// Read a configured value, accepting both the boolean spellings this
    /// setting has always taken and the level names.
    ///
    /// Anything unrecognized is [`Think::Off`] — the same answer the old
    /// boolean read gave for anything that was not truthy, so a typo keeps
    /// costing nothing rather than silently buying maximum deliberation.
    pub fn parse(value: &str) -> Think {
        match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Think::On,
            "low" => Think::Low,
            "medium" | "med" => Think::Medium,
            "high" => Think::High,
            "max" => Think::Max,
            _ => Think::Off,
        }
    }

    /// How much more generation this level implies, for a turn budget.
    ///
    /// A monologue is generated at the same rate as an answer, so deliberation
    /// is wall clock. A boolean could only ever say "double it"; a level can say
    /// how much, and `max` on a slow local model is not `low`.
    ///
    /// Never below what plain thinking already got. [`Think::On`] keeps the
    /// factor of two it has always had, and no level returns less than that
    /// while enabled — a change here that TIGHTENED a budget would time out
    /// turns that currently finish, which is the one outcome worse than waiting.
    pub const fn work_multiplier(self) -> u64 {
        match self {
            Think::Off => 1,
            // Less deliberation than the model's default, but the floor stays
            // where it was: being early is the expensive direction.
            Think::Low | Think::Medium | Think::On => 2,
            Think::High => 3,
            Think::Max => 4,
        }
    }

    /// This level if one was asked for, otherwise `fallback`.
    ///
    /// How a caller's choice composes with the configured default, and the exact
    /// behaviour the boolean `|=` had: a draw that asked for nothing takes the
    /// configuration, and one that asked for something keeps it.
    pub const fn or(self, fallback: Think) -> Think {
        match self {
            Think::Off => fallback,
            chosen => chosen,
        }
    }

    /// The level whose [`Think::label`] is exactly this text.
    ///
    /// The strict reader, for a persisted field rather than a person: it accepts
    /// only what [`Think::label`] writes. [`Think::parse`] answers [`Think::Off`]
    /// for anything it does not know, which would turn a corrupt record into a
    /// run that quietly stopped thinking, and [`Think::from_command`] also takes
    /// `toggle` and the boolean spellings, which are not values anything writes.
    pub fn from_label(text: &str) -> Option<Think> {
        Think::ALL
            .iter()
            .copied()
            .find(|level| level.label() == text)
    }

    /// What a typed `/think` argument asks for, or `None` when it is not one.
    ///
    /// Here rather than in either frontend because both have a `/think`, and two
    /// copies of this table is how a terminal and a fullscreen UI come to accept
    /// different words. `toggle` and a bare argument keep their old meaning — off
    /// becomes on, anything already thinking goes off — so the muscle memory of a
    /// switch survives the ladder that replaced it.
    ///
    /// Unlike [`Think::parse`], an unrecognized word is `None` rather than
    /// [`Think::Off`]. Off is the right reading for a config FILE, where a
    /// missing or broken value should cost nothing; it is the wrong one for a
    /// typed command, where silently turning thinking off is not what the typist
    /// asked for. A usage line is.
    pub fn from_command(arg: &str, current: Think) -> Option<Think> {
        match arg.trim().to_ascii_lowercase().as_str() {
            "toggle" | "" => Some(if current.enabled() {
                Think::Off
            } else {
                Think::On
            }),
            "on" | "yes" | "1" | "true" => Some(Think::On),
            "off" | "no" | "0" | "false" => Some(Think::Off),
            named @ ("low" | "medium" | "med" | "high" | "max") => Some(Think::parse(named)),
            _ => None,
        }
    }

    /// The usage line for `/think`, shared by both frontends for the same reason.
    pub const USAGE: &'static str = "usage: /think [off|on|low|medium|high|max] · reasoning and \
                                     the answer share one budget, so a lower level leaves more \
                                     room to answer";

    /// What to say about a level that was just set.
    pub fn notice(self) -> String {
        match self {
            Think::Off => {
                "thinking disabled · reasoning-capable models answer directly".to_string()
            }
            Think::On => {
                "thinking enabled · reasoning-capable models may spend tokens before answering"
                    .to_string()
            }
            named => format!(
                "thinking set to {} · reasoning and the answer share one budget, so a lower \
                 level leaves more room to answer",
                named.label()
            ),
        }
    }

    /// The next rung down, for a reply that reasoned and never answered.
    ///
    /// Straight to [`Think::Low`] rather than one named step at a time: each rung
    /// is a whole further generation, and on a local model that is wall clock a
    /// person is waiting through. Low is where the budget genuinely changes
    /// hands; the levels between it and max mostly do not. So the ladder from
    /// anywhere above is at most two more calls — `low`, then `off` — and it
    /// terminates.
    pub const fn reduced(self) -> Option<Think> {
        match self {
            Think::Max | Think::High | Think::Medium | Think::On => Some(Think::Low),
            Think::Low => Some(Think::Off),
            Think::Off => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boolean_spellings_this_setting_always_took_still_read() {
        // The compatibility that matters: every value a user could already have
        // in their config file means what it meant.
        for on in ["true", "1", "yes", "on", "TRUE", " true "] {
            assert_eq!(Think::parse(on), Think::On, "{on}");
        }
        for off in ["false", "0", "no", "off", ""] {
            assert_eq!(Think::parse(off), Think::Off, "{off}");
        }
    }

    #[test]
    fn a_level_reads_as_itself_and_a_typo_costs_nothing() {
        assert_eq!(Think::parse("low"), Think::Low);
        assert_eq!(Think::parse("Medium"), Think::Medium);
        assert_eq!(Think::parse("HIGH"), Think::High);
        assert_eq!(Think::parse("max"), Think::Max);
        // Unrecognized is off, which is what the old boolean read did with it.
        // The alternative — treating anything unknown as thinking — would make a
        // misspelling the most expensive kind of mistake.
        assert_eq!(Think::parse("wombat"), Think::Off);
        assert_eq!(Think::parse("maximum"), Think::Off);
    }

    #[test]
    fn a_plain_yes_stays_a_boolean_on_the_wire() {
        // The whole reason `On` is not `High`: a request that never named a
        // level must put the same byte on the wire it always did, so a server
        // too old to know the level vocabulary is unaffected.
        assert_eq!(Think::On.level(), None);
        assert_eq!(Think::Off.level(), None);
        assert_eq!(Think::High.level(), Some("high"));
        assert!(Think::On.enabled());
        assert!(!Think::Off.enabled());
        assert!(Think::Low.enabled());
    }

    #[test]
    fn the_ladder_reaches_off_from_anywhere_and_stops() {
        // It has to terminate: each rung is a full generation, and the failure
        // this exists for is a run that retried the same call forever.
        for start in Think::ALL {
            let mut level = *start;
            let mut rungs = 0;
            while let Some(next) = level.reduced() {
                level = next;
                rungs += 1;
                assert!(rungs <= 2, "{start:?} took {rungs} rungs");
            }
            assert_eq!(level, Think::Off, "{start:?} did not end at off");
        }
        assert_eq!(Think::Max.reduced(), Some(Think::Low));
        assert_eq!(Think::Low.reduced(), Some(Think::Off));
        assert_eq!(Think::Off.reduced(), None);
    }

    #[test]
    fn a_label_round_trips_through_parse() {
        // The label IS the configuration value, so a settings interface that
        // writes what it displays produces a file that reads back.
        for level in Think::ALL {
            assert_eq!(Think::parse(level.label()), *level, "{level:?}");
        }
    }

    #[test]
    fn the_default_is_no_reasoning() {
        assert_eq!(Think::default(), Think::Off);
    }

    #[test]
    fn the_strict_reader_takes_only_what_the_writer_writes() {
        // For a persisted field. It has to reject anything else rather than
        // read it as off, or a corrupt record becomes a run that quietly
        // stopped thinking — a wrong answer wearing the shape of a default.
        for level in Think::ALL {
            assert_eq!(Think::from_label(level.label()), Some(*level));
        }
        for rejected in ["", "true", "1", "yes", "toggle", "MAX", "wombat"] {
            assert_eq!(Think::from_label(rejected), None, "{rejected}");
        }
    }

    #[test]
    fn a_typed_command_keeps_the_switch_it_replaced() {
        // `/think` with no argument still flips, so muscle memory survives.
        assert_eq!(Think::from_command("", Think::Off), Some(Think::On));
        assert_eq!(Think::from_command("", Think::On), Some(Think::Off));
        assert_eq!(Think::from_command("toggle", Think::Max), Some(Think::Off));
        // Anything already deliberating toggles OFF, whatever its level — the
        // one thing a person means by turning it off.
        assert_eq!(Think::from_command("toggle", Think::Low), Some(Think::Off));
        // And a level can be named directly.
        assert_eq!(Think::from_command("high", Think::Off), Some(Think::High));
        assert_eq!(Think::from_command("MED", Think::Off), Some(Think::Medium));
        // Unlike `parse`, an unknown word is a usage error rather than off:
        // silently disabling thinking is not what someone who typed a word meant.
        assert_eq!(Think::from_command("wombat", Think::High), None);
        assert_eq!(Think::parse("wombat"), Think::Off, "parse still defaults");
    }

    #[test]
    fn more_deliberation_never_gets_a_tighter_budget() {
        // A monologue is generated at the answer's rate, so the level is wall
        // clock. The invariant that matters is the floor: no enabled level may
        // be budgeted below the factor of two a plain `think: true` always had,
        // because tightening a budget times out turns that currently finish.
        assert_eq!(Think::Off.work_multiplier(), 1);
        assert_eq!(Think::On.work_multiplier(), 2);
        for level in Think::ALL.iter().filter(|level| level.enabled()) {
            assert!(
                level.work_multiplier() >= Think::On.work_multiplier(),
                "{level:?} would tighten a budget that works today"
            );
        }
        assert!(Think::Max.work_multiplier() > Think::Low.work_multiplier());
        assert!(Think::High.work_multiplier() >= Think::Medium.work_multiplier());
    }

    #[test]
    fn a_configured_level_fills_in_for_a_draw_that_asked_for_nothing() {
        // Exactly what the boolean `|=` did, which is what the call sites relied
        // on: a draw that asked for nothing takes the configuration, and one
        // that asked for something keeps it.
        assert_eq!(Think::Off.or(Think::High), Think::High);
        assert_eq!(Think::Low.or(Think::High), Think::Low);
        assert_eq!(Think::On.or(Think::Off), Think::On);
        assert_eq!(Think::Off.or(Think::Off), Think::Off);
    }
}
