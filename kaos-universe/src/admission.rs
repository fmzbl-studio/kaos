//! Small by default: what may be created, and what may be spent.
//!
//! The old design created a being per mention and billed a turn per message,
//! so cost grew with traffic rather than with work. Admission is the gate the
//! dispatch path consults **before** it calls a model, and it answers two
//! questions in one place:
//!
//! * [`court_for`] — how large a court an objective earns. One being is the
//!   default; a larger court is earned only by an objective that names the
//!   files its court must own, so nothing is created for a charge that has no
//!   artefact.
//! * [`Admission::admit`] — whether a dispatch may spend. It is refused when
//!   the objective's ceiling is already reached, when the being is held or
//!   failed, or when the turn would exceed its own bounds.
//!
//! Every refusal carries a reason, so a refusal is a receipt and not a silent
//! drop. No model call happens inside this module; it exists so that the call
//! does not happen at all.

use std::collections::BTreeMap;

/// Bounds every emanation carries. A being that asks for more is clamped, not
/// refused, so a bounded charge always runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// Turns this being may take in one run.
    pub turns: u32,
    /// Tokens a single turn may hold.
    pub tokens: u64,
    /// Wall-clock seconds the run may take.
    pub wall_secs: u64,
}

impl Bounds {
    /// The default every being is created with: one turn, a small token
    /// reservation, and a short wall clock.
    pub const SMALL: Bounds = Bounds {
        turns: 1,
        tokens: 8_192,
        wall_secs: 300,
    };

    /// The most any being may be granted, whatever it asks for.
    pub const CEILING: Bounds = Bounds {
        turns: 32,
        tokens: 131_072,
        wall_secs: 3_600,
    };

    /// `asked`, clamped into the host's ceiling and never below one turn.
    pub fn bounded(asked: Bounds) -> Bounds {
        Bounds {
            turns: asked.turns.clamp(1, Self::CEILING.turns),
            tokens: asked.tokens.clamp(1_024, Self::CEILING.tokens),
            wall_secs: asked.wall_secs.clamp(30, Self::CEILING.wall_secs),
        }
    }
}

/// How many beings an objective earns.
///
/// One, always, unless the charge names files the court must own. The old
/// design read a roster as a demographic and staffed every mention; this reads
/// it as a work order and staffs only what has an artefact.
pub fn court_for(objective: &str) -> usize {
    let files = files_named(objective);
    if files.is_empty() {
        1
    } else {
        // One being per owned file, capped so a long list cannot staff an army.
        files.len().min(MAX_COURT)
    }
}

/// The largest court one objective may earn.
pub const MAX_COURT: usize = 4;

/// Paths an objective says a being must own: bare tokens that look like files.
///
/// A token is a file if it has an extension or a path separator and is not a
/// version number or an ellipsis. This is deliberately literal — the charge
/// names files, so we read the names, not an interpretation of them.
pub fn files_named(objective: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for raw in objective.split_whitespace() {
        let token = raw.trim_matches(|c: char| {
            !c.is_alphanumeric() && c != '/' && c != '.' && c != '_' && c != '-'
        });
        if token.len() < 3 || !(token.contains('/') || token.contains('.')) {
            continue;
        }
        if token.matches('.').count() > 1 && !token.contains('/') {
            continue;
        }
        let extension = token.rsplit('.').next().unwrap_or_default();
        let is_version = !extension.is_empty()
            && extension.chars().all(|c| c.is_ascii_digit());
        let is_path = token.contains('/');
        let known_extension = matches!(
            extension,
            "rs" | "md"
                | "toml"
                | "json"
                | "diff"
                | "py"
                | "sh"
                | "txt"
                | "yaml"
                | "yml"
                | "lock"
                | "rebis"
                | "ts"
                | "js"
                | "css"
                | "html"
        );
        if is_version && !is_path {
            continue;
        }
        if is_path || known_extension {
            if !found.iter().any(|seen| seen == &token) {
                found.push(token.to_string());
            }
        }
    }
    found
}

/// A spend ceiling, in micro-dollars, so no float is ever stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ceiling {
    pub max_micros: u64,
}

impl Ceiling {
    /// A ceiling from whole dollars.
    pub fn dollars(amount: u64) -> Ceiling {
        Ceiling {
            max_micros: amount.saturating_mul(1_000_000),
        }
    }

    /// The default ceiling for an objective nobody priced: one dollar.
    pub const DEFAULT: Ceiling = Ceiling {
        max_micros: 1_000_000,
    };
}

/// A planned model call: what it is for and what it is expected to cost.
#[derive(Clone, Debug)]
pub struct Dispatch {
    /// The being that would take the turn.
    pub being: String,
    /// The objective the turn belongs to, as charged.
    pub objective: String,
    /// The coalescing key of the message that provoked the turn.
    pub key: String,
    /// Estimated cost of this one call, in micro-dollars.
    pub est_micros: u64,
    /// Tokens the call expects to hold; checked against the being's bounds.
    pub tokens: u64,
    /// Wall-clock seconds the call may take; checked against its bounds.
    pub wall_secs: u64,
}

/// Why a dispatch was refused. A refusal is a receipt, never a silent drop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The objective's ceiling is already reached.
    Ceiling { spent: u64, ceiling: u64 },
    /// This one call would exceed the ceiling even from zero.
    WouldExceedCeiling { estimate: u64, ceiling: u64 },
    /// The being is held by the person; its queue waits.
    Held { being: String },
    /// The being failed; nothing may be queued to it.
    Failed { being: String },
    /// The call asks for more than the being's bounds allow.
    Bounds { asked: u64, allowed: u64, which: &'static str },
}

impl Refusal {
    /// One line, for a receipt or a report.
    pub fn line(&self) -> String {
        match self {
            Refusal::Ceiling { spent, ceiling } => format!(
                "refused: objective has spent {}.{:06} of {}.{:06} dollars",
                spent / 1_000_000,
                spent % 1_000_000,
                ceiling / 1_000_000,
                ceiling % 1_000_000
            ),
            Refusal::WouldExceedCeiling { estimate, ceiling } => format!(
                "refused: one call estimated at {}.{:06} dollars cannot fit {}.{:06}",
                estimate / 1_000_000,
                estimate % 1_000_000,
                ceiling / 1_000_000,
                ceiling % 1_000_000
            ),
            Refusal::Held { being } => format!("refused: {being} is held by the person"),
            Refusal::Failed { being } => format!("refused: {being} has failed; nothing is queued to it"),
            Refusal::Bounds {
                asked,
                allowed,
                which,
            } => format!("refused: {which} bound is {allowed}, call asked for {asked}"),
        }
    }
}

/// Whether a dispatch may proceed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Admit,
    Refuse(Refusal),
}

impl Verdict {
    pub fn is_admitted(&self) -> bool {
        matches!(self, Verdict::Admit)
    }
}

/// Spend and standing, tracked per objective and per being.
///
/// This is the object the dispatch path holds. It is deliberately plain: a
/// map of what was spent, a set of beings that cannot receive, and nothing
/// else, so its state is inspectable in a receipt.
#[derive(Clone, Debug, Default)]
pub struct Admission {
    spent_micros: BTreeMap<String, u64>,
    held: BTreeMap<String, bool>,
    failed: BTreeMap<String, bool>,
}

impl Admission {
    pub fn new() -> Admission {
        Admission::default()
    }

    /// Record a spend against an objective.
    pub fn charge(&mut self, objective: &str, micros: u64) {
        *self.spent_micros.entry(objective.to_string()).or_insert(0) =
            self.spent(objective).saturating_add(micros);
    }

    /// What an objective has spent so far.
    pub fn spent(&self, objective: &str) -> u64 {
        self.spent_micros.get(objective).copied().unwrap_or(0)
    }

    /// Mark a being held (by the person) or released.
    pub fn hold(&mut self, being: &str, held: bool) {
        self.held.insert(being.to_string(), held);
    }

    /// Mark a being failed or recovered.
    pub fn fail(&mut self, being: &str, failed: bool) {
        self.failed.insert(being.to_string(), failed);
    }

    /// Whether a being may be sent work at all: never queue to a held or
    /// failed being, whatever its budget.
    pub fn routable(&self, being: &str) -> bool {
        !self.held.get(being).copied().unwrap_or(false)
            && !self.failed.get(being).copied().unwrap_or(false)
    }

    /// The gate the dispatch path calls before the model call.
    ///
    /// Order matters: standing first, so a refused dispatch never learns a
    /// cost, then the ceiling, then the call's own bounds.
    pub fn admit(&self, dispatch: &Dispatch, ceiling: Ceiling, bounds: Bounds) -> Verdict {
        if self.failed.get(&dispatch.being).copied().unwrap_or(false) {
            return Verdict::Refuse(Refusal::Failed {
                being: dispatch.being.clone(),
            });
        }
        if self.held.get(&dispatch.being).copied().unwrap_or(false) {
            return Verdict::Refuse(Refusal::Held {
                being: dispatch.being.clone(),
            });
        }
        if dispatch.est_micros > ceiling.max_micros {
            return Verdict::Refuse(Refusal::WouldExceedCeiling {
                estimate: dispatch.est_micros,
                ceiling: ceiling.max_micros,
            });
        }
        let spent = self.spent(&dispatch.objective);
        if spent.saturating_add(dispatch.est_micros) > ceiling.max_micros {
            return Verdict::Refuse(Refusal::Ceiling {
                spent,
                ceiling: ceiling.max_micros,
            });
        }
        if dispatch.tokens > bounds.tokens {
            return Verdict::Refuse(Refusal::Bounds {
                asked: dispatch.tokens,
                allowed: bounds.tokens,
                which: "token",
            });
        }
        if dispatch.wall_secs > bounds.wall_secs {
            return Verdict::Refuse(Refusal::Bounds {
                asked: dispatch.wall_secs,
                allowed: bounds.wall_secs,
                which: "wall-clock",
            });
        }
        Verdict::Admit
    }
}

/// A turn that would only restate what is already stored.
///
/// Such a turn is *free*: the caller renders it from the store and calls no
/// model. This is the narration turn the failure data counted, and the check
/// is kept here beside admission so both halves of "do not spend" live
/// together.
pub fn is_narration(prompt: &str) -> bool {
    let text = prompt.trim().to_lowercase();
    if text.is_empty() {
        return true;
    }
    const NARRATION: &[&str] = &[
        "summarize",
        "summarise",
        "give a status",
        "status report",
        "report your status",
        "what is the current state",
        "restate",
        "recap",
        "describe the state",
        "confirm you have",
        "list what you have done",
    ];
    const WORK: &[&str] = &[
        "build",
        "fix",
        "write",
        "run",
        "test",
        "inspect",
        "diagnose",
        "reproduce",
        "measure",
        "edit",
        "change",
        "implement",
        "verify",
        "compare",
        "decide",
        "design",
    ];
    if WORK
        .iter()
        .any(|verb| text.split(|c: char| !c.is_alphanumeric()).any(|word| word == *verb))
    {
        return false;
    }
    NARRATION.iter().any(|phrase| text.contains(phrase))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dispatch(being: &str, est_micros: u64) -> Dispatch {
        Dispatch {
            being: being.into(),
            objective: "the charge".into(),
            key: "charge".into(),
            est_micros,
            tokens: 1_024,
            wall_secs: 60,
        }
    }

    #[test]
    fn a_charge_that_names_no_file_earns_one_being() {
        assert_eq!(court_for("Make the queue bounded and prove it."), 1);
        assert_eq!(court_for(""), 1);
        assert_eq!(court_for("Investigate the backlog, no artefacts expected"), 1);
    }

    #[test]
    fn a_charge_earns_a_being_per_file_it_must_own() {
        let objective = "Write CORE_RESET_DESIGN.md and the change set to CORE_RESET.diff";
        let files = files_named(objective);
        assert_eq!(files, vec!["CORE_RESET_DESIGN.md", "CORE_RESET.diff"]);
        assert_eq!(court_for(objective), 2);
        // Version numbers and bare prose are not files.
        assert!(files_named("bump to 1.2 and note it").is_empty());
        assert_eq!(court_for("bump to 1.2 and note it"), 1);
    }

    #[test]
    fn a_court_is_never_larger_than_the_cap() {
        let many = "a.rs b.rs c.rs d.rs e.rs f.rs g.rs h.rs";
        assert_eq!(court_for(many), MAX_COURT);
    }

    #[test]
    fn bounds_are_clamped_into_the_hosts_ceiling() {
        let huge = Bounds::bounded(Bounds {
            turns: 9_999,
            tokens: u64::MAX,
            wall_secs: u64::MAX,
        });
        assert_eq!(huge, Bounds::CEILING);
        let zero = Bounds::bounded(Bounds {
            turns: 0,
            tokens: 0,
            wall_secs: 0,
        });
        assert_eq!(zero.turns, 1, "a bounded charge still gets its turn");
    }

    #[test]
    fn the_ceiling_is_enforced_before_the_call_and_names_what_it_refused() {
        let mut admission = Admission::new();
        let ceiling = Ceiling::dollars(2);
        let bounds = Bounds::SMALL;
        assert!(admission
            .admit(&dispatch("worker", 500_000), ceiling, bounds)
            .is_admitted());
        admission.charge("the charge", 1_800_000);
        let verdict = admission.admit(&dispatch("worker", 300_000), ceiling, bounds);
        match verdict {
            Verdict::Refuse(refusal) => {
                assert!(refusal.line().contains("1.800000"), "{}", refusal.line());
            }
            Verdict::Admit => panic!("a dispatch past the ceiling must be refused"),
        }
        // One oversized call is refused even with nothing spent.
        let fresh = Admission::new();
        assert!(matches!(
            fresh.admit(&dispatch("worker", 3_000_000), ceiling, bounds),
            Verdict::Refuse(Refusal::WouldExceedCeiling { .. })
        ));
    }

    #[test]
    fn nothing_is_ever_queued_to_a_held_or_failed_being() {
        let mut admission = Admission::new();
        let ceiling = Ceiling::DEFAULT;
        admission.hold("worker", true);
        assert!(!admission.routable("worker"));
        assert!(matches!(
            admission.admit(&dispatch("worker", 1), ceiling, Bounds::SMALL),
            Verdict::Refuse(Refusal::Held { .. })
        ));
        admission.hold("worker", false);
        admission.fail("worker", true);
        assert!(matches!(
            admission.admit(&dispatch("worker", 1), ceiling, Bounds::SMALL),
            Verdict::Refuse(Refusal::Failed { .. })
        ));
        admission.fail("worker", false);
        assert!(admission.routable("worker"));
    }

    #[test]
    fn a_call_past_its_own_bounds_is_refused() {
        let admission = Admission::new();
        let mut call = dispatch("worker", 1);
        call.tokens = 999_999;
        match admission.admit(&call, Ceiling::DEFAULT, Bounds::SMALL) {
            Verdict::Refuse(refusal) => assert!(refusal.line().contains("token")),
            Verdict::Admit => panic!("must be bounded"),
        }
    }

    #[test]
    fn narration_turns_are_free_and_work_turns_are_not() {
        assert!(is_narration("Summarize the current state of the charge."));
        assert!(is_narration("Give a status report."));
        assert!(is_narration(""));
        assert!(!is_narration("Summarize the failures, then fix the queue."));
        assert!(!is_narration("Inspect the dispatch path and report what you find."));
    }
}
