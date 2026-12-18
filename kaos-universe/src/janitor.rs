//! Restart semantics: the janitor pass, and the churn scenario that proves it.
//!
//! On resume, the design does not trust what it left: leases that outlived
//! their holder are failed fast, queued work that duplicates what is already
//! queued is collapsed, and every surviving being is reported in one line.
//! This is the pass that turns a restart from a stampede into a census.
//!
//! The scenario in [`churn`] is the charge's proof: 200 messages offered to
//! one being, through the new discipline, must leave a bounded backlog. The
//! same traffic through the old discipline (append everything, no key) is
//! computed beside it so the comparison is measured in one run rather than
//! asserted from memory.

use std::collections::VecDeque;

use crate::queue_key::{self, Outcome};

/// A leased run: work handed to a being for a while.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub being: String,
    /// When the lease was taken, in the host's own seconds.
    pub since: u64,
    /// How long it was good for.
    pub ttl: u64,
}

impl Lease {
    /// Whether the lease is stale at `now`.
    pub fn is_stale(&self, now: u64) -> bool {
        now.saturating_sub(self.since) > self.ttl
    }
}

/// What the janitor did, one field per duty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JanitorReport {
    /// Leases failed fast because their holder is gone past its ttl.
    pub stale_leases: Vec<String>,
    /// Queued items collapsed because an equivalent item was already queued.
    pub collapsed: usize,
    /// Acknowledgement-only items refused at the source.
    pub refused_acks: usize,
    /// Items shed because a queue was over its cap.
    pub shed: usize,
    /// One line per being that still has work.
    pub survivors: Vec<String>,
}

impl JanitorReport {
    /// The single line a person reads after a restart.
    pub fn summary(&self) -> String {
        format!(
            "{} stale lease(s) failed fast, {} duplicate item(s) collapsed, \
             {} acknowledgement(s) refused, {} item(s) shed, {} being(s) surviving",
            self.stale_leases.len(),
            self.collapsed,
            self.refused_acks,
            self.shed,
            self.survivors.len()
        )
    }
}

/// Run the janitor over a restart.
///
/// `queues` is the queued work per being, as it was read back from the store.
/// `leases` are the runs that were in flight. `held` and `failed` name beings
/// that may not receive work. The queues are rebuilt in place through
/// [`queue_key::push`], so the janitor's rules and the running system's rules
/// are the same function.
pub fn janitor(
    queues: &mut std::collections::BTreeMap<String, VecDeque<String>>,
    leases: &[Lease],
    held: &[String],
    failed: &[String],
    now: u64,
) -> JanitorReport {
    let mut report = JanitorReport::default();

    for lease in leases {
        if lease.is_stale(now) {
            report.stale_leases.push(lease.being.clone());
        }
    }

    let unroutable: Vec<String> = held.iter().chain(failed.iter()).cloned().collect();

    for (being, queue) in queues.iter_mut() {
        let original: Vec<String> = queue.iter().cloned().collect();
        if unroutable.iter().any(|blocked| blocked == being) {
            // Never hold work for a being that cannot receive it.
            report.shed += original.len();
            queue.clear();
            continue;
        }
        let mut rebuilt: VecDeque<String> = VecDeque::new();
        let outcomes = queue_key::push_all(&mut rebuilt, original.iter());
        for outcome in outcomes {
            match outcome {
                Outcome::Coalesced => report.collapsed += 1,
                Outcome::DroppedAck => report.refused_acks += 1,
                Outcome::Shed => report.shed += 1,
                Outcome::Queued => {}
            }
        }
        *queue = rebuilt;
        if !queue.is_empty() {
            report
                .survivors
                .push(format!("{being}: {} queued item(s)", queue.len()));
        }
    }

    report.survivors.sort();
    report
}

/// The measured comparison between the old and new queue disciplines, on one
/// run of traffic. Both numbers come from the same messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Churn {
    /// Messages offered.
    pub offered: usize,
    /// Backlog under the old rule: every message appended, nothing keyed.
    pub old_backlog: usize,
    /// Backlog under the new rule: coalesced, capped, acks refused.
    pub new_backlog: usize,
    pub outcomes: Outcomes,
}

/// How the new rule classified the traffic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcomes {
    pub queued: usize,
    pub coalesced: usize,
    pub refused_acks: usize,
    pub shed: usize,
}

impl Churn {
    /// Whether the backlog stayed bounded where the old design reached 1012.
    pub fn bounded(&self) -> bool {
        self.new_backlog <= queue_key::MAX_DEPTH
    }

    /// The one line the audit quotes.
    pub fn line(&self) -> String {
        format!(
            "{} messages: old backlog {}, new backlog {} ({} queued, {} coalesced, \
             {} acks refused, {} shed)",
            self.offered,
            self.old_backlog,
            self.new_backlog,
            self.outcomes.queued,
            self.outcomes.coalesced,
            self.outcomes.refused_acks,
            self.outcomes.shed
        )
    }
}

/// Run `messages` through both disciplines and measure.
pub fn churn<I, S>(messages: I) -> Churn
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let offered: Vec<String> = messages
        .into_iter()
        .map(|message| message.as_ref().to_string())
        .collect();
    let mut old: VecDeque<String> = VecDeque::new();
    let mut new: VecDeque<String> = VecDeque::new();
    let mut outcomes = Outcomes::default();
    for message in &offered {
        // The old rule: append everything. This is what reached 1012.
        old.push_back(message.clone());
        match queue_key::push(&mut new, message) {
            Outcome::Queued => outcomes.queued += 1,
            Outcome::Coalesced => outcomes.coalesced += 1,
            Outcome::DroppedAck => outcomes.refused_acks += 1,
            Outcome::Shed => outcomes.shed += 1,
        }
    }
    Churn {
        offered: offered.len(),
        old_backlog: old.len(),
        new_backlog: new.len(),
        outcomes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn queue(items: &[&str]) -> VecDeque<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn two_hundred_messages_stay_bounded_where_the_old_design_reached_a_thousand() {
        // The charge's scenario: a court churning coordination traffic. Most
        // of it is receipt; the rest repeats a handful of subjects.
        let mut messages: Vec<String> = Vec::new();
        for n in 0..150 {
            messages.push(format!("Launch #{n} started"));
        }
        for n in 0..30 {
            messages.push(format!("Acknowledged, launch #{n} received"));
        }
        for n in 0..20 {
            messages.push(format!("Rebuild subject {n} and report the result"));
        }
        assert_eq!(messages.len(), 200);

        let measured = churn(&messages);
        assert_eq!(measured.offered, 200);
        assert_eq!(measured.old_backlog, 200, "the old rule kept everything");
        assert!(measured.bounded(), "{}", measured.line());
        assert_eq!(measured.new_backlog, 20, "{}", measured.line());
        assert_eq!(measured.outcomes.refused_acks, 180);
        assert_eq!(measured.outcomes.queued, 20);
        assert_eq!(measured.outcomes.shed, 0);

        // Coordination traffic alone — the shape that reached 1012 — leaves
        // nothing at all: the manager is woken by the worker's result report.
        let notices: Vec<String> = (0..1012)
            .map(|n| format!("Launch #{n} started"))
            .collect();
        let notices = churn(&notices);
        assert_eq!(notices.old_backlog, 1012);
        assert_eq!(notices.new_backlog, 0, "{}", notices.line());

        // Work that genuinely exceeds the cap is bounded, and every shed item
        // is counted rather than lost silently.
        let work: Vec<String> = (0..200)
            .map(|n| format!("Repair module {n} and report the diff"))
            .collect();
        let work = churn(&work);
        assert_eq!(work.old_backlog, 200);
        assert_eq!(work.new_backlog, queue_key::MAX_DEPTH);
        assert_eq!(work.outcomes.shed, 200 - queue_key::MAX_DEPTH);
        assert!(work.bounded(), "{}", work.line());
    }

    #[test]
    fn the_janitor_fails_stale_leases_fast_and_collapses_duplicates() {
        let mut queues: BTreeMap<String, VecDeque<String>> = BTreeMap::new();
        queues.insert(
            "Builder".into(),
            queue(&[
                "Launch #41 started",
                "Launch #42 started",
                "Acknowledged.",
                "Build the rotor",
                "build the rotor!",
            ]),
        );
        queues.insert("Idle".into(), VecDeque::new());
        // A lease held by a being that is gone: taken 900s ago, good for 600.
        let leases = vec![Lease {
            being: "Ghost".into(),
            since: 100,
            ttl: 600,
        }];
        let report = janitor(&mut queues, &leases, &[], &[], 1_000);
        assert_eq!(report.stale_leases, vec!["Ghost"]);
        // Three receipt items go: two launch notices and one acknowledgement.
        assert_eq!(report.refused_acks, 3);
        // One rotor instruction collapses into one; the two launches were
        // refused before they reached the key. Four items in, two survive.
        assert_eq!(report.collapsed, 1);
        // Five items in, one matter out: the two launches and the
        // acknowledgement are refused, and the two rotor instructions are one
        // item. Nothing is silently lost — the report counts each removal.
        assert_eq!(queues["Builder"].len(), 1);
        assert_eq!(report.survivors, vec!["Builder: 1 queued item(s)"]);
        assert!(report.summary().contains("1 stale lease(s)"));
    }

    #[test]
    fn the_janitor_holds_nothing_for_a_held_or_failed_being() {
        let mut queues: BTreeMap<String, VecDeque<String>> = BTreeMap::new();
        queues.insert("Held".into(), queue(&["Build the rotor", "Fix the wing"]));
        queues.insert("Broken".into(), queue(&["Review the hull"]));
        queues.insert("Ready".into(), queue(&["Ship the hull"]));
        let report = janitor(
            &mut queues,
            &[],
            &["Held".to_string()],
            &["Broken".to_string()],
            0,
        );
        assert!(queues["Held"].is_empty());
        assert!(queues["Broken"].is_empty());
        assert_eq!(queues["Ready"].len(), 1);
        assert_eq!(report.shed, 3);
        assert_eq!(report.survivors, vec!["Ready: 1 queued item(s)"]);
    }

    #[test]
    fn a_live_lease_is_left_alone() {
        let leases = vec![Lease {
            being: "Builder".into(),
            since: 990,
            ttl: 600,
        }];
        let mut queues: BTreeMap<String, VecDeque<String>> = BTreeMap::new();
        let report = janitor(&mut queues, &leases, &[], &[], 1_000);
        assert!(report.stale_leases.is_empty());
    }
}
