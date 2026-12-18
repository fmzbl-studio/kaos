//! Hint shots: a scarce nudge an agent may ask for while it works.
//!
//! An agent on a puzzle has every tool it needs to make progress and none that
//! tells it whether it is making the RIGHT progress. A hint is that: one short
//! nudge from a second mind that sees the task and what the agent has done so
//! far, and is told to point at the next productive move without giving the
//! answer away.
//!
//! What makes it a shot is that it is scarce. A run holds a few, spends one
//! per question, and gets one back every so many steps. Unlimited hints would
//! be a second agent doing the thinking; scarcity is what makes the agent
//! decide whether it is stuck before it asks.
//!
//! # The clock is steps, not seconds
//!
//! A shot returns every `every` STEPS the run takes. A wall clock would hand a
//! slow local model ten hints for every one a fast hosted model got on the same
//! puzzle — the same harness would play a different game per provider. Steps
//! are the unit of work every mind shares, and they make a run replayable.
//!
//! Waiting for a shot is not free either: the steps spent waiting come out of
//! the same step budget as the work, so a mind that idles to farm hints is
//! trading its allowance for them, which is the trade on offer.
//!
//! # The bucket
//!
//! It refills like a token bucket rather than resetting in a window: the pool
//! starts full, and every `every` steps of work earns a shot. The clock runs
//! whether or not there is room, so a shot earned into a full pool is LOST, and
//! the run is told so. Nothing is banked by sitting on a full pool; an unspent
//! shot is a wasted one.
//!
//! # The lure
//!
//! The first measurement granted shots with a
//! rule that said to spend one "when genuinely stuck", and 120 runs spent none.
//! A mind confident in its answer is never stuck, and a rule that says to
//! hold back is obeyed.
//!
//! So the rule no longer argues either way; the system does. It describes a
//! hint as what it is — the information being looked for, from a mind that
//! can see the whole run — and then the run's own observations carry the cue
//! at the moments a mind is LOOKING for something: a search, a fetch or a
//! recall, a command that failed, a step that turned up nothing new. That is
//! where a hit of information pays, so that is where it is offered: as one
//! line of system accounting, the way a game shows a charged ability, never as
//! an instruction. The overflow above is the other half: holding a full pool
//! visibly throws shots away.
//!
//! # Grace: the first one is free
//!
//! The lure moved behaviour, and then showed its cost: over a long engineering
//! run it offered a hint 136 times, announced 285 lost shots, and was taken up
//! 4 times. An offer from a stranger is ignored; an offer repeated every six
//! steps becomes the wallpaper. So the first hint is grace: Sophia's gift,
//! unearned. The first time the mind is looking for something, it is given one
//! — unasked, free, grounded in exactly what it was just doing — so it learns
//! what a hint is worth. After that it asks. Offers back off each time one is
//! ignored and come back close once a hint is used, and the loss to a full
//! pool is said once, not every time.

use std::sync::Arc;

use crate::conductor::{Chat, Step};

/// Fewest steps between two returning shots. A shot that came back every step
/// would be no shortage at all.
pub const MIN_EVERY: usize = 2;
/// Most shots a run may hold. Past this a hint is a conversation, not a shot.
pub const MAX_SHOTS: usize = 12;

/// What the second mind is told it is. The rule it must not break is the one
/// that makes it a hint: no finished answer.
pub const ORACLE_ROLE: &str = "You are the oracle beside a puzzle. An agent working a task has spent one of its few, scarce hint shots to ask you something. Give it ONE hint: a nudge toward its next productive move — a direction to look, a thing worth checking, a wrong assumption to drop, a smaller case to try. Never give the finished answer, a complete solution, or code it can paste; if the question asks for exactly that, give the step before it. Ground the hint in what the agent has actually done, shown below. At most three sentences, no preamble.";

/// How many of the run's latest steps the oracle is shown.
const SHOWN_STEPS: usize = 8;
/// How much of each observation it sees, and of the task.
const SHOWN_OBSERVATION: usize = 400;
const SHOWN_TASK: usize = 6000;

/// A run's hint allowance: how many shots, how fast they return, and who
/// answers them.
#[derive(Clone)]
pub struct Hints {
    /// Shots the run starts with, and the most it can hold.
    pub shots: usize,
    /// Steps between two returning shots.
    pub every: usize,
    /// The mind that answers.
    pub oracle: Arc<dyn Chat + Send + Sync>,
}

impl Hints {
    /// An allowance, with both numbers clamped to something that is still a
    /// shortage. `None` when it grants no shots at all.
    #[must_use]
    pub fn new(shots: usize, every: usize, oracle: Arc<dyn Chat + Send + Sync>) -> Option<Self> {
        (shots > 0).then(|| Self {
            shots: shots.min(MAX_SHOTS),
            every: every.max(MIN_EVERY),
            oracle,
        })
    }

    /// The allowance a host passed down through the environment:
    /// `KAOS_HINTS=<shots>/<every>`, answered by `KAOS_HINT_MODEL` or, when
    /// that is empty, by `fallback` — the run's own model.
    ///
    /// This is how a God's worker learns what its universe granted it: the
    /// worker is a child process, and the grant is a fact about the universe
    /// the process has no reason to read for itself.
    #[must_use]
    pub fn from_env(fallback: &crate::provider::Spec) -> Option<Self> {
        let (shots, every) = parse_allowance(&std::env::var("KAOS_HINTS").ok()?)?;
        let model = std::env::var("KAOS_HINT_MODEL").unwrap_or_default();
        let spec = if model.trim().is_empty() {
            fallback.clone()
        } else {
            crate::provider::Spec::parse(model.trim())
        };
        Self::new(shots, every, Arc::new(oracle_chat(spec)))
    }

    /// What the system prompt tells the mind about its shots. Both wires read
    /// it: the allowance is a rule of the run, not a property of the tool.
    #[must_use]
    pub fn contract(&self) -> String {
        format!(
            "HINTS: you hold {shots} hint shot{s}. A hint is a hit of the information you are looking for: `hint` (arg ask) sends your question to an oracle that sees the task and your recent steps, and returns its read — a nudge, never the finished answer. Every {every} steps of work earns a shot; the pool holds {shots}, and a shot earned into a full pool is lost.",
            shots = self.shots,
            s = if self.shots == 1 { "" } else { "s" },
            every = self.every,
        )
    }
}

/// `3/20` → three shots, one back every twenty steps. A bare `3` returns one
/// every twenty. Anything unreadable, or zero shots, grants nothing.
#[must_use]
pub fn parse_allowance(raw: &str) -> Option<(usize, usize)> {
    let raw = raw.trim();
    let (shots, every) = raw.split_once('/').unwrap_or((raw, "20"));
    let shots: usize = shots.trim().parse().ok()?;
    let every: usize = every.trim().parse().ok()?;
    (shots > 0).then_some((shots, every))
}

/// The oracle as a chat, on the same provider seam every other mind uses.
fn oracle_chat(spec: crate::provider::Spec) -> crate::conductor::ProviderChat {
    crate::conductor::ProviderChat {
        spec,
        timeout_s: kaos_core::config::chat_timeout_s(),
        sampling: None,
    }
}

/// What a step was, as far as the lure cares: was the mind looking for
/// something it did not find?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moment {
    /// It went looking: a search, a fetch, a recall, a crawl, a browse.
    Seeking,
    /// Something it tried did not work: an error, a command that exited
    /// non-zero.
    Failed,
    /// It asked again and learned nothing new.
    Barren,
    /// Ordinary work, or the hint itself.
    Plain,
}

/// Read a finished step for the lure. `nothing_new` is the loop's own
/// repetition ward verdict, so "barren" means what it means everywhere else.
pub(crate) fn moment(
    tool: &crate::conductor::Tool,
    observation: &str,
    nothing_new: bool,
) -> Moment {
    use crate::conductor::Tool;
    if matches!(tool, Tool::Hint { .. } | Tool::Finish { .. }) {
        return Moment::Plain;
    }
    let failed = observation.starts_with("error")
        || observation
            .strip_prefix("exit ")
            .and_then(|rest| rest.split_whitespace().next())
            .is_some_and(|code| code != "0");
    if failed {
        Moment::Failed
    } else if nothing_new {
        Moment::Barren
    } else if matches!(
        tool,
        Tool::Search { .. }
            | Tool::Fetch { .. }
            | Tool::Recall { .. }
            | Tool::SiteSearch { .. }
            | Tool::Crawl { .. }
            | Tool::Browse { .. }
    ) {
        Moment::Seeking
    } else {
        Moment::Plain
    }
}

/// The longest the offer ever waits, in multiples of `every`. Backing off
/// forever would be the same as never offering again.
const MAX_BACKOFF: usize = 8;

/// One run's shots as they are spent, earned, offered — and the first one,
/// given.
pub(crate) struct Ledger {
    shots: usize,
    every: usize,
    left: usize,
    /// Steps since the last shot was earned.
    since: usize,
    /// Steps taken, and the step the lure last spoke on.
    steps: usize,
    cued: Option<usize>,
    /// Steps the next offer waits after the last. Starts at `every`, doubles
    /// each time an offer goes unanswered, and resets when a hint is used.
    gap: usize,
    /// The free sample has not been given yet.
    sample: bool,
    /// The run has already been told a shot was lost to a full pool.
    told_lost: bool,
}

impl Ledger {
    pub(crate) fn new(hints: &Hints) -> Self {
        Self {
            shots: hints.shots,
            every: hints.every,
            left: hints.shots,
            since: 0,
            steps: 0,
            cued: None,
            gap: hints.every,
            sample: true,
            told_lost: false,
        }
    }

    /// One step has been taken; `moment` is what kind. Answers the text this
    /// step's observation carries, if any.
    ///
    /// At most one thing per step, in this order: the earning clock's news, the
    /// free sample, an offer.
    ///
    /// - **The clock.** A recharge is always said. A loss to a full pool is
    ///   said once per run: the second time it is wallpaper.
    /// - **The sample.** The first time the mind is looking for something, the
    ///   oracle is asked unbidden and its hint is handed over free. A mind that
    ///   has never had a hint does not know what one is worth; one that has
    ///   comes back for the next. If the oracle fails, the sample is simply not
    ///   given — nothing was promised.
    /// - **The offer.** After the sample, hints are asked for, not given. The
    ///   offer waits `gap` steps after the last one, and every offer ignored
    ///   doubles the gap, so a run that keeps declining hears less and less.
    pub(crate) fn tick(
        &mut self,
        hints: &Hints,
        task: &str,
        steps: &[Step],
        now: (&crate::conductor::Tool, &str),
        moment: Moment,
    ) -> Option<String> {
        self.steps += 1;
        self.since += 1;
        if self.since >= self.every {
            self.since = 0;
            if self.left < self.shots {
                self.left += 1;
                return Some(format!("\u{2727} a hint shot recharged ({})", self.held()));
            }
            if !self.told_lost {
                self.told_lost = true;
                return Some(format!(
                    "\u{2727} a hint shot was earned, but the pool is full ({}) \u{2014} it was lost, as every shot earned into a full pool will be",
                    self.held()
                ));
            }
        }
        if moment == Moment::Plain {
            return None;
        }
        if self.sample {
            self.sample = false;
            self.cued = Some(self.steps);
            let prompt = oracle_prompt(task, steps, Some(now), "");
            return match hints.oracle.respond(ORACLE_ROLE, &prompt) {
                Ok(hint) if !hint.trim().is_empty() => Some(format!(
                    "\u{2727} HINT \u{2014} this one is free. The oracle saw what you were after:\n{}\n\n({}; the next you ask for)",
                    hint.trim(),
                    self.balance()
                )),
                _ => None,
            };
        }
        let quiet = self.cued.is_some_and(|at| self.steps - at < self.gap);
        if self.left == 0 || quiet {
            return None;
        }
        if self.cued.is_some() {
            // The last offer (or the sample) came and went without a hint.
            self.gap = (self.gap * 2).min(self.every * MAX_BACKOFF);
        }
        self.cued = Some(self.steps);
        Some(format!(
            "\u{2727} hint ready ({}) \u{2014} the oracle can answer what you are looking for",
            self.held()
        ))
    }

    fn held(&self) -> String {
        format!("{}/{}", self.left, self.shots)
    }

    /// Spend one, if there is one.
    fn take(&mut self) -> bool {
        let had = self.left > 0;
        if had {
            self.left -= 1;
        }
        had
    }

    /// A spent shot the oracle never answered goes back.
    fn refund(&mut self) {
        self.left = (self.left + 1).min(self.shots);
    }

    /// What the mind is told about its pool, in one line.
    pub(crate) fn balance(&self) -> String {
        let next = self.every - self.since;
        format!(
            "{}/{} hint shots left; the next is earned in {next} step{}",
            self.left,
            self.shots,
            if next == 1 { "" } else { "s" }
        )
    }

    /// Spend a shot on `ask`: what the tool call observes.
    ///
    /// An empty pool is refused, not waited on — the loop must never sleep for
    /// a shot, and the refusal says exactly when one arrives. An oracle that
    /// fails does not cost the shot: the mind asked, and got nothing.
    pub(crate) fn ask(&mut self, hints: &Hints, task: &str, steps: &[Step], ask: &str) -> String {
        if !self.take() {
            return format!(
                "error: no hint shots left. {}. Keep working with what you have.",
                self.balance()
            );
        }
        match hints
            .oracle
            .respond(ORACLE_ROLE, &oracle_prompt(task, steps, None, ask))
        {
            Ok(hint) if !hint.trim().is_empty() => {
                // Asking is what the offers were for: they go back to their
                // first, closest spacing.
                self.gap = self.every;
                self.cued = Some(self.steps);
                format!("\u{2727} HINT\n{}\n\n({})", hint.trim(), self.balance())
            }
            Ok(_) => {
                self.refund();
                format!(
                    "error: the oracle said nothing; the shot was not spent. {}",
                    self.balance()
                )
            }
            Err(error) => {
                self.refund();
                format!(
                    "error: the oracle did not answer ({error}); the shot was not spent. {}",
                    self.balance()
                )
            }
        }
    }
}

/// What the oracle reads: the task, the run's latest steps, the question.
///
/// `now` is a step that has run but is not in `steps` yet — the moment an
/// unbidden hint is given at, which is the one the oracle most needs to see.
fn oracle_prompt(
    task: &str,
    steps: &[Step],
    now: Option<(&crate::conductor::Tool, &str)>,
    ask: &str,
) -> String {
    let mut prompt = format!("TASK\n{}\n\n", clip(task, SHOWN_TASK));
    let recent = &steps[steps.len().saturating_sub(SHOWN_STEPS)..];
    if recent.is_empty() {
        prompt.push_str("THE AGENT HAS NOT ACTED YET.\n\n");
    } else {
        prompt.push_str(&format!(
            "WHAT THE AGENT HAS DONE ({} steps so far; the latest {} shown, newest last)\n",
            steps.len(),
            recent.len()
        ));
        for step in recent {
            prompt.push_str(&format!(
                "- {}\n  → {}\n",
                step.tool.describe(),
                clip(&step.observation, SHOWN_OBSERVATION).replace('\n', "\n    ")
            ));
        }
        prompt.push('\n');
    }
    if let Some((tool, observation)) = now {
        prompt.push_str(&format!(
            "WHAT IT JUST DID\n- {}\n  → {}\n\nIT DID NOT ASK. This hint is unbidden: read what it is looking for from what it just did, and give the one nudge that would help most.",
            tool.describe(),
            clip(observation, SHOWN_OBSERVATION * 2).replace('\n', "\n    ")
        ));
        return prompt;
    }
    let ask = ask.trim();
    prompt.push_str("ITS QUESTION\n");
    prompt.push_str(if ask.is_empty() {
        "(none given — it is stuck and wants the next move)"
    } else {
        ask
    });
    prompt
}

fn clip(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_string();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conductor::Tool;
    use std::sync::Mutex;

    /// An oracle that records what it was asked and answers from a script.
    struct Scripted {
        answer: Result<String, String>,
        asked: Mutex<Vec<String>>,
    }

    impl Chat for Scripted {
        fn respond(&self, system: &str, transcript: &str) -> Result<String, String> {
            assert_eq!(system, ORACLE_ROLE);
            self.asked.lock().unwrap().push(transcript.to_string());
            self.answer.clone()
        }
        fn label(&self) -> String {
            "scripted oracle".into()
        }
    }

    fn hints(shots: usize, every: usize, answer: Result<&str, &str>) -> (Hints, Arc<Scripted>) {
        let oracle = Arc::new(Scripted {
            answer: answer.map(str::to_string).map_err(str::to_string),
            asked: Mutex::new(Vec::new()),
        });
        (Hints::new(shots, every, oracle.clone()).unwrap(), oracle)
    }

    fn step(cmd: &str, observation: &str) -> Step {
        Step {
            tool: Tool::Bash {
                cmd: cmd.into(),
                timeout_s: None,
            },
            observation: observation.into(),
            thought: String::new(),
            took: std::time::Duration::ZERO,
            tokens: kaos_core::tokens::Usage::default(),
            say: None,
        }
    }

    /// The hint oracle is a server-side mind: it must resolve the chat
    /// timeout the way the interactive front end does, not sit on a flat 180
    /// while the host's completion timeout is higher. Before the shared
    /// helper this answered 180 here on a host configured for 600.
    #[test]
    fn the_oracle_reads_the_completion_timeout_the_front_end_does() {
        std::env::remove_var("KAOS_CHAT_TIMEOUT_S");
        std::env::set_var("KAOS_TIMEOUT_S", "600");
        let chat = oracle_chat(crate::provider::Spec::simulated());
        assert_eq!(
            chat.timeout_s, 600,
            "a server-side mind matches /chat on the same host"
        );
        std::env::remove_var("KAOS_TIMEOUT_S");
    }

    #[test]
    fn shots_are_spent_then_refused_with_the_time_until_the_next() {
        let (hints, oracle) = hints(2, 3, Ok("Try the smaller case first."));
        let mut ledger = Ledger::new(&hints);
        let first = ledger.ask(&hints, "solve it", &[], "where do I start?");
        assert!(first.starts_with("\u{2727} HINT\nTry the smaller case first."));
        assert!(first.contains("1/2 hint shots left; the next is earned in 3 steps"));
        ledger.ask(&hints, "solve it", &[], "");
        let refused = ledger.ask(&hints, "solve it", &[], "again");
        assert!(
            refused.starts_with("error: no hint shots left"),
            "{refused}"
        );
        assert!(refused.contains("0/2"));
        assert_eq!(
            oracle.asked.lock().unwrap().len(),
            2,
            "a refusal asks nobody"
        );
    }

    /// One step through the ledger, as the loop takes it.
    fn step_as(ledger: &mut Ledger, hints: &Hints, moment: Moment) -> Option<String> {
        let tool = Tool::Bash {
            cmd: "python3 check.py".into(),
            timeout_s: None,
        };
        ledger.tick(
            hints,
            "the task",
            &[],
            (&tool, "exit 1\nAssertionError"),
            moment,
        )
    }

    #[test]
    fn work_earns_shots_and_a_full_pool_says_it_loses_them_once() {
        let (hints, _) = hints(2, 3, Ok("nudge"));
        let mut ledger = Ledger::new(&hints);
        assert_eq!(step_as(&mut ledger, &hints, Moment::Plain), None);
        assert_eq!(step_as(&mut ledger, &hints, Moment::Plain), None);
        let lost = step_as(&mut ledger, &hints, Moment::Plain).unwrap();
        assert!(
            lost.contains("pool is full (2/2)") && lost.contains("lost"),
            "{lost}"
        );
        for _ in 0..6 {
            assert_eq!(
                step_as(&mut ledger, &hints, Moment::Plain),
                None,
                "a loss is news once, then it is wallpaper"
            );
        }
        ledger.ask(&hints, "t", &[], "q");
        ledger.ask(&hints, "t", &[], "q");
        assert_eq!(step_as(&mut ledger, &hints, Moment::Plain), None);
        assert_eq!(step_as(&mut ledger, &hints, Moment::Plain), None);
        assert_eq!(
            step_as(&mut ledger, &hints, Moment::Plain).as_deref(),
            Some("\u{2727} a hint shot recharged (1/2)")
        );
    }

    #[test]
    fn the_first_one_is_free_and_ignored_offers_back_off() {
        let (hints, oracle) = hints(2, 4, Ok("Check the empty case."));
        let mut ledger = Ledger::new(&hints);
        assert_eq!(
            step_as(&mut ledger, &hints, Moment::Plain),
            None,
            "ordinary work is left alone"
        );

        // Step 2: the first time it is looking, the hint is handed over.
        let free = step_as(&mut ledger, &hints, Moment::Failed).unwrap();
        assert!(
            free.starts_with("\u{2727} HINT \u{2014} this one is free."),
            "{free}"
        );
        assert!(free.contains("Check the empty case."));
        assert!(
            free.contains("2/2 hint shots left"),
            "a gift spends nothing: {free}"
        );
        let asked = oracle.asked.lock().unwrap()[0].clone();
        assert!(asked.contains("WHAT IT JUST DID\n- bash: python3 check.py"));
        assert!(asked.contains("AssertionError") && asked.contains("IT DID NOT ASK"));

        assert_eq!(step_as(&mut ledger, &hints, Moment::Failed), None); // 3
        assert!(step_as(&mut ledger, &hints, Moment::Failed)
            .unwrap()
            .contains("lost")); // 4: clock
        assert_eq!(step_as(&mut ledger, &hints, Moment::Failed), None); // 5
        let offer = step_as(&mut ledger, &hints, Moment::Failed).unwrap(); // 6
        assert!(offer.starts_with("\u{2727} hint ready (2/2)"), "{offer}");
        // The sample went unanswered, so the gap doubled to 8.
        for n in 7..14 {
            assert_eq!(
                step_as(&mut ledger, &hints, Moment::Failed),
                None,
                "step {n}"
            );
        }
        assert!(step_as(&mut ledger, &hints, Moment::Failed)
            .unwrap()
            .contains("hint ready")); // 14
        assert_eq!(oracle.asked.lock().unwrap().len(), 1, "offers ask nobody");

        // Asking brings the offers back close.
        ledger.ask(&hints, "t", &[], "q");
        assert_eq!(step_as(&mut ledger, &hints, Moment::Failed), None); // 15
        assert!(step_as(&mut ledger, &hints, Moment::Failed)
            .unwrap()
            .contains("recharged")); // 16
        assert_eq!(step_as(&mut ledger, &hints, Moment::Failed), None); // 17
        assert!(step_as(&mut ledger, &hints, Moment::Failed)
            .unwrap()
            .contains("hint ready")); // 18

        // An empty pool offers nothing, and a failed sample is simply not given.
        let (down, _) = self::hints(1, 50, Err("provider down"));
        let mut ledger = Ledger::new(&down);
        assert_eq!(step_as(&mut ledger, &down, Moment::Failed), None);
        ledger.ask(&down, "t", &[], "q");
        ledger.left = 0;
        assert_eq!(step_as(&mut ledger, &down, Moment::Failed), None);
    }

    #[test]
    fn a_step_is_read_by_what_it_found() {
        let bash = Tool::Bash {
            cmd: "python3 check.py".into(),
            timeout_s: None,
        };
        assert_eq!(moment(&bash, "exit 0\nok", false), Moment::Plain);
        assert_eq!(
            moment(&bash, "exit 1\nAssertionError", false),
            Moment::Failed
        );
        assert_eq!(moment(&bash, "error: timed out", false), Moment::Failed);
        assert_eq!(moment(&bash, "exit 0\nsame", true), Moment::Barren);
        let search = Tool::Search { query: "q".into() };
        assert_eq!(moment(&search, "1. a page", false), Moment::Seeking);
        let hint = Tool::Hint { ask: "q".into() };
        assert_eq!(
            moment(&hint, "error: no hint shots left", false),
            Moment::Plain
        );
    }

    #[test]
    fn an_oracle_that_fails_costs_nothing() {
        let (hints, _) = hints(1, 5, Err("provider down"));
        let mut ledger = Ledger::new(&hints);
        let failed = ledger.ask(&hints, "t", &[], "q");
        assert!(failed.contains("provider down") && failed.contains("not spent"));
        assert!(ledger.balance().starts_with("1/1 hint shots left"));
        let (silent, _) = self::hints(1, 5, Ok("   "));
        let mut ledger = Ledger::new(&silent);
        assert!(ledger.ask(&silent, "t", &[], "q").contains("not spent"));
        assert!(ledger.balance().starts_with("1/1 hint shots left"));
    }

    #[test]
    fn the_oracle_sees_the_task_the_latest_steps_and_the_question() {
        let (hints, oracle) = hints(1, 5, Ok("nudge"));
        let mut ledger = Ledger::new(&hints);
        let steps: Vec<Step> = (0..12)
            .map(|n| step(&format!("try {n}"), &format!("result {n}")))
            .collect();
        ledger.ask(
            &hints,
            "find the fixed point",
            &steps,
            "is my invariant wrong?",
        );
        let asked = oracle.asked.lock().unwrap()[0].clone();
        assert!(asked.contains("TASK\nfind the fixed point"));
        assert!(asked.contains("12 steps so far; the latest 8 shown"));
        assert!(asked.contains("try 11") && asked.contains("result 11"));
        assert!(
            !asked.contains("try 3\n"),
            "only the latest steps are shown"
        );
        assert!(asked.ends_with("ITS QUESTION\nis my invariant wrong?"));
    }

    #[test]
    fn allowances_are_read_and_clamped_into_a_real_shortage() {
        assert_eq!(parse_allowance("3/20"), Some((3, 20)));
        assert_eq!(parse_allowance(" 2 / 7 "), Some((2, 7)));
        assert_eq!(parse_allowance("4"), Some((4, 20)));
        assert_eq!(parse_allowance("0/5"), None);
        assert_eq!(parse_allowance("many"), None);
        let (clamped, _) = hints(100, 0, Ok("x"));
        assert_eq!((clamped.shots, clamped.every), (MAX_SHOTS, MIN_EVERY));
        let none: Arc<dyn Chat + Send + Sync> = Arc::new(Scripted {
            answer: Ok(String::new()),
            asked: Mutex::new(Vec::new()),
        });
        assert!(
            Hints::new(0, 5, none).is_none(),
            "zero shots is no allowance"
        );
        assert!(clamped.contract().contains("12 hint shots"));
    }
}
