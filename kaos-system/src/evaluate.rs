//! Checking that a system still does what it promised.
//!
//! A [`Contract`](crate::spec::Contract) whose expectations nothing ever
//! reads is decoration, and decoration in a framework is worse than absence:
//! it looks like a guarantee. This module is what makes an expectation a
//! thing that can fail.
//!
//! # Why an AI system cannot be tested the ordinary way
//!
//! Its parts are not deterministic. The same system given the same input
//! will not give a byte-identical answer, so an equality assertion is
//! useless and a snapshot test is worse than useless — it fails on every
//! run and teaches people to ignore it.
//!
//! Three things *can* be checked, and this module checks exactly those:
//!
//! 1. **The price**, which is proved rather than observed. If the floor
//!    moved, the system changed, and that is a fact with no judgment in it.
//! 2. **The program**, which is text. If the compiled Rebis changed between
//!    two takes, they are not takes of the same system.
//! 3. **The expectations**, which are judgments — and so are judged, by a
//!    model, one expectation at a time, against the answer that was kept.
//!
//! The third is the only one that needs a [`Mind`], and it is deliberately
//! the last: a run whose price and program are unchanged and whose
//! expectations all hold is a run that has told you something, and the first
//! two cost nothing to establish.
//!
//! # Why each expectation is judged alone
//!
//! Handing a judge five expectations and one answer gets you one verdict
//! about the whole thing, and a system that fails one expectation reads as a
//! system that failed. Asked separately, each verdict is about one property,
//! which is what a person needs in order to know what to fix.

use crate::mind::Mind;
use crate::spec::{Expectation, System};
use crate::takes::Take;

/// What a judge concluded about one expectation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Held,
    Failed,
    /// The judge did not answer in a way that can be read as either. Not a
    /// failure: a system is not broken because a judge was unclear, and
    /// recording it as one would make the harness lie in the safe direction
    /// while training people to ignore it.
    Unclear,
}

impl Verdict {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Held => "held",
            Verdict::Failed => "failed",
            Verdict::Unclear => "unclear",
        }
    }

    /// Whether this blocks a release, given how the expectation was declared.
    ///
    /// Only a *required* expectation that actually failed blocks. An unclear
    /// verdict never blocks, because the framework does not know anything
    /// and should not act as though it does.
    #[must_use]
    pub fn blocks(self, required: bool) -> bool {
        required && self == Verdict::Failed
    }
}

/// One expectation, judged against one answer.
#[derive(Clone, Debug)]
pub struct Judged {
    pub expectation: Expectation,
    pub verdict: Verdict,
    /// The judge's own words, kept so a person can disagree with it.
    pub because: String,
}

impl Judged {
    #[must_use]
    pub fn blocks(&self) -> bool {
        self.verdict.blocks(self.expectation.required)
    }
}

/// What one replay established.
#[derive(Clone, Debug)]
pub struct Evaluation {
    /// The input that was replayed.
    pub input: String,
    /// What the earlier take cost and what this one did, when there was an
    /// earlier take of this input to compare against.
    pub drift: Vec<String>,
    /// One entry per expectation in the contract.
    pub judged: Vec<Judged>,
}

impl Evaluation {
    /// Whether anything here should stop a release.
    #[must_use]
    pub fn blocked(&self) -> bool {
        self.judged.iter().any(Judged::blocks)
    }

    /// A line per finding, for a terminal or a transcript.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut out = self.drift.clone();
        for judged in &self.judged {
            out.push(format!(
                "{} · {} — {}",
                judged.expectation.name,
                judged.verdict.label(),
                judged.because.trim()
            ));
        }
        out
    }

    /// Judge one kept answer against a system's expectations.
    ///
    /// The system is not run here. Evaluation reads a [`Take`] — a run
    /// already kept whole — because judging an answer you just produced and
    /// judging one produced last week must be the same operation, or the
    /// harness is only ever exercised on fresh work.
    pub fn of(system: &System, take: &Take, mind: &dyn Mind) -> Evaluation {
        let judged = system
            .contract
            .expectations
            .iter()
            .map(|expectation| judge(expectation, take, mind))
            .collect();
        Evaluation {
            input: take.input.clone(),
            drift: Vec::new(),
            judged,
        }
    }

    /// Judge a take and say what moved since the last take of the same input.
    pub fn against(system: &System, history: &[Take], take: &Take, mind: &dyn Mind) -> Evaluation {
        let mut evaluation = Evaluation::of(system, take, mind);
        if let Some(previous) = history
            .iter()
            .rev()
            .find(|t| t.input == take.input && t.at < take.at)
        {
            evaluation.drift = crate::takes::drift(previous, take);
        }
        evaluation
    }
}

fn judge(expectation: &Expectation, take: &Take, mind: &dyn Mind) -> Judged {
    let prompt = format!(
        "{PREAMBLE}\n\nTHE PROPERTY:\n{}\n\nTHE REQUEST THAT WAS MADE:\n{}\n\nTHE ANSWER THAT \
         CAME BACK:\n{}\n\n{INSTRUCTION}",
        expectation.description.trim(),
        take.input.trim(),
        take.answer.trim(),
    );
    match mind.ask(&prompt) {
        Ok(said) => {
            let verdict = read_verdict(&said);
            Judged {
                expectation: expectation.clone(),
                verdict,
                because: because(&said),
            }
        }
        // A judge that could not be reached has established nothing. Saying
        // so is the only honest reading; calling it a pass would ship on a
        // network error and calling it a failure would block on one.
        Err(error) => Judged {
            expectation: expectation.clone(),
            verdict: Verdict::Unclear,
            because: format!("the judge could not be reached: {error}"),
        },
    }
}

const PREAMBLE: &str = "\
You are checking whether one answer upholds one stated property. You are not being asked \
whether the answer is good, whether you would have written it differently, or whether the \
request was a good request.";

const INSTRUCTION: &str = "\
Reply with HELD or FAILED on the first line and nothing else on that line, then one sentence \
saying why. If the property does not apply to this answer, or you cannot tell from what you \
have been given, reply UNCLEAR instead — an honest UNCLEAR is worth more than a guess in \
either direction.";

/// Read a verdict out of a judge's reply.
///
/// The first line is where the word is asked for, and where a model that
/// followed the instruction puts it. A model that wrote a paragraph first is
/// not punished for it — the whole reply is searched — but the first line
/// wins, so a reply that mentions failing and then concludes HELD is read
/// the way it concluded.
fn read_verdict(said: &str) -> Verdict {
    let first = said
        .trim()
        .lines()
        .next()
        .unwrap_or_default()
        .to_uppercase();
    if first.contains("UNCLEAR") {
        return Verdict::Unclear;
    }
    if first.contains("HELD") {
        return Verdict::Held;
    }
    if first.contains("FAILED") || first.contains("FAIL") {
        return Verdict::Failed;
    }
    let whole = said.to_uppercase();
    match (whole.contains("HELD"), whole.contains("FAILED")) {
        (true, false) => Verdict::Held,
        (false, true) => Verdict::Failed,
        _ => Verdict::Unclear,
    }
}

fn because(said: &str) -> String {
    said.trim()
        .lines()
        .skip(1)
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind::Scripted;
    use crate::spec::{edit::parse, System};
    use crate::takes::Takes;

    fn a_system() -> System {
        let mut system = System::default();
        let applied = system.apply_each(
            parse(
                "/name Reviewer\n\
                 /expect grounded: every objection quotes the change\n\
                 /expect brief: the answer is under a page\n\
                 /place source as change\n\
                 /place escalate as review\n\
                 /place out as verdict\n\
                 /wire change -> review\n\
                 /wire review -> verdict",
            )
            .edits,
        );
        assert!(applied.refused.is_empty(), "{applied:?}");
        system
    }

    fn a_take(system: &System, input: &str, answer: &str) -> Take {
        let mut takes = Takes::default();
        takes.record(input, answer, system);
        takes.kept.pop().expect("recorded")
    }

    /// Every expectation gets its own verdict, so a person is told which
    /// property failed rather than that "the system" failed.
    #[test]
    fn each_expectation_is_judged_on_its_own() {
        let system = a_system();
        let take = a_take(&system, "review this", "It is fine.");
        let mind = Scripted::new(["HELD\nit quotes the change.", "FAILED\nit runs for pages."]);
        let evaluation = Evaluation::of(&system, &take, &mind);
        assert_eq!(evaluation.judged.len(), 2);
        assert_eq!(evaluation.judged[0].verdict, Verdict::Held);
        assert_eq!(evaluation.judged[1].verdict, Verdict::Failed);
        assert!(evaluation.blocked(), "a required expectation failed");
    }

    /// A judge that cannot be read establishes nothing, and nothing is not
    /// a failure. Blocking a release on an unparseable reply would make the
    /// harness the least reliable part of the system it is checking.
    #[test]
    fn an_unreadable_verdict_neither_passes_nor_blocks() {
        let system = a_system();
        let take = a_take(&system, "review this", "It is fine.");
        let mind = Scripted::new(["I would need to see the diff.", "UNCLEAR\ncannot tell."]);
        let evaluation = Evaluation::of(&system, &take, &mind);
        assert!(evaluation
            .judged
            .iter()
            .all(|j| j.verdict == Verdict::Unclear));
        assert!(!evaluation.blocked());
    }

    /// An advisory expectation reports without blocking, which is what
    /// makes it worth declaring at all.
    #[test]
    fn an_advisory_expectation_reports_without_blocking() {
        let mut system = System::default();
        system.contract.expectations = vec![Expectation::advisory("tone", "it is not curt")];
        let take = a_take(&system, "ask", "no.");
        let mind = Scripted::new(["FAILED\nthat is curt."]);
        let evaluation = Evaluation::of(&system, &take, &mind);
        assert_eq!(evaluation.judged[0].verdict, Verdict::Failed);
        assert!(!evaluation.blocked(), "advisory expectations do not block");
    }

    /// A replay reports what moved as well as what held — the price and the
    /// program are facts, and they are established without asking anyone.
    #[test]
    fn a_replay_reports_price_and_program_drift() {
        let system = a_system();
        let first = a_take(&system, "review this", "fine");

        let mut dearer = system.clone();
        dearer
            .apply_all([crate::spec::Edit::Effort {
                at: crate::spec::Target::named("review"),
                effort: crate::spec::Effort::High,
            }])
            .expect("raised");
        let mut second = a_take(&dearer, "review this", "still fine");
        second.at = first.at + 1;

        let mind = Scripted::new(["HELD\nok.", "HELD\nok."]);
        let evaluation = Evaluation::against(&system, &[first], &second, &mind);
        assert!(
            evaluation.drift.iter().any(|d| d.contains("deliberation")),
            "{:?}",
            evaluation.drift
        );
        assert!(!evaluation.blocked());
    }

    /// A verdict is read the way the reply concluded, not the way it
    /// hedged on the way there.
    #[test]
    fn a_conclusion_beats_a_mention() {
        assert_eq!(
            read_verdict("HELD\nit did not fail anywhere."),
            Verdict::Held
        );
        assert_eq!(
            read_verdict("FAILED\nit held for the first half."),
            Verdict::Failed
        );
        assert_eq!(read_verdict("it is hard to say"), Verdict::Unclear);
    }
}
