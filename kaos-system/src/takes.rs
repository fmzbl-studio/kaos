//! Takes: one run kept whole, and what can honestly be compared between two.
//!
//! An AI system cannot be tested the way ordinary code is, because its parts
//! are not deterministic — the same system given the same input will not
//! give a byte-identical answer, so an equality assertion is useless and a
//! snapshot test is worse than useless.
//!
//! What can be done is comparison. A [`Take`] is one run kept whole: the
//! input, the answer, the exact program that produced it, and what that
//! program was proved to cost. Replay the same input and you get a second
//! take, and now there is something to look at — did the price move, did the
//! program change, does the answer still satisfy what the first one did.
//!
//! This module answers the first two, which are facts. The third is a
//! judgment and belongs to [`crate::evaluate`], which reads takes from here.
//! Keeping the evidence honestly is the part that has to be right, and it is
//! the part that is here.

use crate::spec::{cost::Price, Built, System};
use serde::{Deserialize, Serialize};

/// One run, kept.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Take {
    /// When it ran, in seconds since the epoch.
    pub at: u64,
    /// What went in.
    pub input: String,
    /// What came out.
    pub answer: String,
    /// The exact Rebis that ran.
    ///
    /// Kept as source rather than as a graph, because a graph is a drawing
    /// and the source is what actually ran — and a replay must run what ran,
    /// not what the canvas happens to look like now.
    pub source: String,
    /// A fingerprint of `source`, so two takes can be compared for identity
    /// without holding both programs in hand.
    #[serde(default)]
    pub source_hash: String,
    /// Which system this was a run of, when it had a name to give.
    #[serde(default)]
    pub system: String,
    pub fires: u32,
    pub weight: u32,
    /// What the person called this take, if they kept it deliberately.
    #[serde(default)]
    pub name: String,
}

impl Take {
    /// Whether two takes ran the same program.
    #[must_use]
    pub fn same_program_as(&self, other: &Take) -> bool {
        if self.source_hash.is_empty() || other.source_hash.is_empty() {
            self.source == other.source
        } else {
            self.source_hash == other.source_hash
        }
    }
}

/// Everything kept, oldest first.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Takes {
    pub kept: Vec<Take>,
}

impl Takes {
    /// Record a run of a system, pricing it from the system itself.
    pub fn record(&mut self, input: &str, answer: &str, system: &System) {
        let built = system.build();
        self.record_built(input, answer, system, &built);
    }

    /// Record a run of an artifact that was already compiled.
    ///
    /// A system can be edited while its run is in flight. Recording from the
    /// live system in that situation would attach the answer to a later
    /// drawing rather than to the source that actually executed, which is
    /// exactly the kind of quiet lie a record exists to prevent.
    pub fn record_built(&mut self, input: &str, answer: &str, system: &System, built: &Built) {
        self.kept.push(Take {
            at: now(),
            input: input.to_string(),
            answer: answer.to_string(),
            source: built.source.clone(),
            source_hash: built.source_hash.clone(),
            system: system.manifest.id.clone(),
            fires: built.price.fires,
            weight: built.price.weight,
            name: String::new(),
        });
    }

    /// Record a run whose source is known but whose system is not to hand.
    pub fn record_source(&mut self, input: &str, answer: &str, source: &str, price: Price) {
        self.kept.push(Take {
            at: now(),
            input: input.to_string(),
            answer: answer.to_string(),
            source_hash: crate::spec::source_hash(source),
            source: source.to_string(),
            system: String::new(),
            fires: price.fires,
            weight: price.weight,
            name: String::new(),
        });
    }

    #[must_use]
    pub fn last(&self) -> Option<&Take> {
        self.kept.last()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// What changed between two takes of the same input.
    #[must_use]
    pub fn drift(&self, a: &Take, b: &Take) -> Vec<String> {
        drift(a, b)
    }

    /// Every take of one input, oldest first.
    #[must_use]
    pub fn history_of(&self, input: &str) -> Vec<&Take> {
        self.kept.iter().filter(|t| t.input == input).collect()
    }

    /// The take before `take` of the same input, if there is one.
    #[must_use]
    pub fn previous(&self, take: &Take) -> Option<&Take> {
        self.kept
            .iter()
            .rev()
            .find(|t| t.input == take.input && t.at < take.at)
    }
}

/// What changed between two takes.
///
/// Reports the two things that can be compared honestly — the price and the
/// program — and deliberately does not compare the answers. Two different
/// answers to the same question may both be right, and a harness that flags
/// every difference as a regression is a harness people learn to ignore.
/// Whether the *answer* still holds up is a judgment, and judgments live in
/// [`crate::evaluate`].
#[must_use]
pub fn drift(a: &Take, b: &Take) -> Vec<String> {
    let mut out = Vec::new();
    if a.fires != b.fires {
        out.push(format!(
            "the floor moved: {} calls then, {} now",
            a.fires, b.fires
        ));
    }
    if a.weight != b.weight {
        out.push(format!(
            "deliberation moved: {} then, {} now",
            a.weight, b.weight
        ));
    }
    if !a.same_program_as(b) {
        out.push("the program itself changed between these takes".to_string());
    }
    if out.is_empty() {
        out.push("same program, same price — only the answer differs".to_string());
    }
    out
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{edit::parse, Effort, Target};

    fn a_system(effort: Effort) -> System {
        let mut system = System::default();
        let applied = system.apply_each(
            parse(
                "/name Reviewer\n\
                 /place source as change\n\
                 /place escalate as review\n\
                 /wire change -> review\n\
                 /brief review: Review it.",
            )
            .edits,
        );
        assert!(applied.refused.is_empty(), "{applied:?}");
        system
            .apply_all([crate::spec::Edit::Effort {
                at: Target::named("review"),
                effort,
            }])
            .expect("set");
        system
    }

    /// A take keeps the source that ran, not the drawing — so a replay runs
    /// what ran.
    #[test]
    fn a_take_keeps_what_actually_ran() {
        let system = a_system(Effort::Low);
        let mut takes = Takes::default();
        takes.record("review this", "looks sound", &system);
        let take = takes.last().expect("recorded");
        assert!(rebis_lang::parse(&take.source).is_ok(), "{}", take.source);
        assert_eq!(take.fires, 2);
        assert_eq!(take.system, "reviewer");
        assert!(!take.source_hash.is_empty());
    }

    /// Drift reports the price and the program, and says plainly when only
    /// the answer differs — which is the common case and is not a fault.
    #[test]
    fn drift_reports_the_comparable_and_not_the_answer() {
        let cheap = a_system(Effort::Low);
        let dear = a_system(Effort::High);
        let mut takes = Takes::default();
        takes.record("q", "one answer", &cheap);
        takes.record("q", "another answer", &cheap);
        let same = drift(&takes.kept[0], &takes.kept[1]);
        assert_eq!(same.len(), 1);
        assert!(same[0].contains("only the answer differs"), "{same:?}");

        takes.record("q", "third", &dear);
        let moved = drift(&takes.kept[0], &takes.kept[2]);
        assert!(
            moved.iter().any(|m| m.contains("deliberation moved")),
            "{moved:?}"
        );
        assert!(
            moved.iter().any(|m| m.contains("program itself changed")),
            "{moved:?}"
        );
    }

    #[test]
    fn takes_of_one_input_are_kept_in_order() {
        let system = a_system(Effort::Low);
        let mut takes = Takes::default();
        takes.record("a", "1", &system);
        takes.record("b", "2", &system);
        takes.record("a", "3", &system);
        let a = takes.history_of("a");
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].answer, "1");
        assert_eq!(a[1].answer, "3");
    }
}
