//! Why a being is not moving, read from files alone.
//!
//! "The agents stay stalled, or they await to receive something" was the
//! report, and every cause behind it was already on disk: a queue under a
//! paused or held manager, a confirmation only a person can give, a God a
//! window holds, a God muted from dispatch, a charge parked after its last
//! failure, a wire retrying, a turn with no step for many minutes. Nothing
//! said which one. [`diagnose`] says it per being, in one line a person or
//! Abraxas can act on, and costs no model call: Abraxas's roster carries it
//! every turn and `kaos pleroma health` prints it.

use crate::cosmos::God;
use crate::time::{Scope, Watch};
use serde_json::Value;
use std::path::Path;

/// A running turn this long without a step is called hung.
const STEPLESS_MS: u64 = 20 * 60_000;

/// One being that is not moving, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stall {
    /// `Archon/Angel`, as rites and `kaos pleroma send` address it.
    pub address: String,
    /// What it waits on, and what would move it.
    pub reason: String,
    /// The same, typed: what a surface acts on.
    pub cause: Cause,
    /// The God it belongs to, by id.
    pub god: String,
    /// The being, by id.
    pub being: u64,
    /// Charges waiting in its queue.
    pub queued: usize,
}

/// How a being above holds a branch still.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Paused: an order, taken back by resuming it.
    Paused,
    /// Held: kept from new work until it is raised again.
    Held,
}

impl Hold {
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Paused => "paused",
            Self::Held => "held",
        }
    }
}

/// Why a being is not moving: each case names one thing that would move it
/// ([`Cause::fix`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A turn runs with no step for this many minutes.
    Hung { minutes: u64 },
    /// It asks a person to confirm, in the God's window.
    Confirmation,
    /// Its charges were parked after their last failure.
    Parked { charges: usize, why: String },
    /// Work waits under a paused or held being: itself, or a manager above.
    Holder { id: u64, name: String, hold: Hold },
    /// Its God is muted from dispatch.
    Muted,
    /// A window holds the God, and runs it or nothing does.
    Window,
    /// A background turn its chat has not reconciled stands in front.
    Background,
    /// Nothing hosts its Pleroma.
    Unhosted,
    /// Its wire failed and is retried with backoff.
    Retrying { retries: u64 },
    /// Its time stands still: this clock, at or above it, is frozen.
    Frozen { by: Scope },
}

/// The one act that would move a stalled being.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Replace the Pleroma's Demiurge: a hung turn is requeued.
    Restart,
    /// Open the God's window: a person answers there, or it runs there.
    Open,
    /// Raise this being (`Archon/Angel`) in place: `demiurge revive`.
    Revive { address: String },
    /// Resume this paused being of the same God.
    Resume { being: u64 },
    /// Let the God take new work again (unmute it).
    Release,
    /// Thaw this clock.
    Thaw(Scope),
    /// Raise the Pleroma's Demiurge.
    Raise,
    /// Make every Demiurge pass now instead of after its sleep.
    Wake,
}

impl Cause {
    /// What would move it.
    #[must_use]
    pub fn fix(&self, god: &str, address: &str) -> Fix {
        match self {
            Self::Hung { .. } => Fix::Restart,
            Self::Confirmation | Self::Window | Self::Background => Fix::Open,
            Self::Parked { .. } => Fix::Revive {
                address: address.to_string(),
            },
            Self::Holder {
                id,
                hold: Hold::Paused,
                ..
            } => Fix::Resume { being: *id },
            Self::Holder {
                name,
                hold: Hold::Held,
                ..
            } => Fix::Revive {
                address: format!("{god}/{name}"),
            },
            Self::Muted => Fix::Release,
            Self::Unhosted => Fix::Raise,
            Self::Retrying { .. } => Fix::Wake,
            Self::Frozen { by } => Fix::Thaw(by.clone()),
        }
    }

    /// A word for the kind of wait, for a column or a filter.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Hung { .. } => "hung",
            Self::Confirmation => "asks",
            Self::Parked { .. } => "parked",
            Self::Holder {
                hold: Hold::Paused, ..
            } => "paused",
            Self::Holder {
                hold: Hold::Held, ..
            } => "held",
            Self::Muted => "muted",
            Self::Window => "window",
            Self::Background => "behind",
            Self::Unhosted => "unhosted",
            Self::Retrying { .. } => "retrying",
            Self::Frozen { .. } => "frozen",
        }
    }
}

impl Stall {
    /// What would move it.
    #[must_use]
    pub fn fix(&self) -> Fix {
        self.cause.fix(
            self.address.split('/').next().unwrap_or_default(),
            &self.address,
        )
    }
}

fn age_ms(path: &Path, now: u64) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let at = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    Some(now.saturating_sub(u64::try_from(at).unwrap_or(u64::MAX)))
}

/// Every being of `god` that has work and is not moving, with the reason.
/// `hosted` is whether a Demiurge (or window) serves the God's Pleroma at all;
/// `now` is the clock in milliseconds. Its time is read from its Pleroma's
/// clocks (cached for a few seconds).
#[must_use]
pub fn diagnose(god: &God, hosted: bool, now: u64) -> Vec<Stall> {
    let watch = crate::time::watch_cached(&god.root);
    diagnose_in(god, hosted, now, watch.as_deref())
}

/// [`diagnose`] under clocks the caller already holds: `None` when no clock
/// governs the God.
#[must_use]
pub fn diagnose_in(god: &God, hosted: bool, now: u64, watch: Option<&Watch>) -> Vec<Stall> {
    let Some(state) = std::fs::read_to_string(god.root.join("workspace.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return Vec::new();
    };
    let agents = state["agents"].as_array().cloned().unwrap_or_default();
    let named = |id: u64| {
        agents
            .iter()
            .find(|agent| agent["id"].as_u64() == Some(id))
            .and_then(|agent| agent["name"].as_str())
            .unwrap_or("?")
            .to_string()
    };
    let tree = watch
        .map(|_| crate::time::beings_of(&agents))
        .unwrap_or_default();
    let mut stalls = Vec::new();
    for agent in &agents {
        let Some(id) = agent["id"].as_u64() else {
            continue;
        };
        let queued = agent["queue"].as_array().map_or(0, Vec::len);
        let parked = agent["parked"].as_array().map_or(0, Vec::len);
        let status = agent["status"].as_str().unwrap_or("idle");
        let address = format!("{}/{}", god.name, named(id));
        let mut say = |reason: String, cause: Cause| {
            stalls.push(Stall {
                address: address.clone(),
                reason,
                cause,
                god: god.id.clone(),
                being: id,
                queued,
            });
        };
        if status == "running" {
            if let Some(age) = age_ms(&god.root.join("headless").join(format!("{id}.trace")), now)
                .filter(|age| *age >= STEPLESS_MS)
            {
                say(
                    format!(
                        "running with no step for {} min — hung; `kaos pleroma demiurge restart` requeues it",
                        age / 60_000
                    ),
                    Cause::Hung { minutes: age / 60_000 },
                );
            }
            continue;
        }
        if status == "awaiting confirmation" {
            say(
                "awaiting a person's confirmation in the God's window".into(),
                Cause::Confirmation,
            );
            continue;
        }
        if parked > 0 && queued == 0 {
            let why: String = agent["parked_reason"]
                .as_str()
                .or_else(|| agent["parked"].as_array()?.last()?["reason"].as_str())
                .unwrap_or("failed for good")
                .chars()
                .take(120)
                .collect();
            say(
                format!(
                    "{parked} charge(s) parked: {why} — `kaos pleroma demiurge revive \"{}\"` re-queues them",
                    address
                ),
                Cause::Parked { charges: parked, why },
            );
            continue;
        }
        if queued == 0 {
            continue;
        }
        // Who holds the branch: the being itself or a manager above it.
        let mut ancestor = Some(id);
        let mut seen = std::collections::BTreeSet::new();
        let mut holder = None;
        while let Some(current) = ancestor {
            if !seen.insert(current) {
                break;
            }
            let Some(above) = agents
                .iter()
                .find(|agent| agent["id"].as_u64() == Some(current))
            else {
                break;
            };
            if above["paused"].as_bool() == Some(true) {
                holder = Some((current, Hold::Paused));
                break;
            }
            if above["held"].as_bool() == Some(true) {
                holder = Some((current, Hold::Held));
                break;
            }
            ancestor = above["manager"].as_u64();
        }
        // A being whose time stands frozen takes no turn, as dispatch skips it.
        let frozen = watch.and_then(|watch| watch.reading(&watch.chain(&tree, id), now).frozen_by);
        let (reason, cause) = if let Some((who, hold)) = holder {
            let how = hold.word();
            let reason = if who == id {
                format!("{queued} queued, but it is {how} — `kaos pleroma demiurge revive \"{address}\"`")
            } else {
                format!(
                    "{queued} queued under {} which is {how} — revive {}/{}",
                    named(who),
                    god.name,
                    named(who)
                )
            };
            (
                reason,
                Cause::Holder {
                    id: who,
                    name: named(who),
                    hold,
                },
            )
        } else if state["dispatch_enabled"].as_bool() == Some(false) || god.held {
            (
                format!("{queued} queued, but its God is muted from dispatch (held)"),
                Cause::Muted,
            )
        } else if let Some(by) = frozen {
            (
                format!(
                    "{queued} queued, but its time stands still: {} is frozen — thaw it",
                    by.describe()
                ),
                Cause::Frozen { by },
            )
        } else if god.open {
            (format!("{queued} queued while a window holds the God — that window runs it, or close it"), Cause::Window)
        } else if crate::workspace::background_turn_pending(&god.root, id) {
            (
                format!("{queued} queued behind a background turn its chat has not reconciled"),
                Cause::Background,
            )
        } else if !hosted {
            (format!("{queued} queued and nothing hosts this Pleroma — `kaos pleroma demiurge raise`"), Cause::Unhosted)
        } else if let Some(retries) = agent["dispatch_retries"].as_u64().filter(|n| *n > 0) {
            (
                format!(
                    "{queued} queued, its wire failed {retries} time(s); retrying with backoff"
                ),
                Cause::Retrying { retries },
            )
        } else {
            // Owed and takeable: it is simply in line.
            continue;
        };
        say(reason, cause);
    }
    stalls
}

/// Stalls across `gods`, one line each, at most `limit` lines.
#[must_use]
pub fn render(gods: &[&God], hosted: bool, now: u64, limit: usize) -> String {
    let stalls: Vec<Stall> = gods
        .iter()
        .flat_map(|god| diagnose(god, hosted, now))
        .collect();
    if stalls.is_empty() {
        return String::new();
    }
    let mut text = format!("STALLED ({} being(s) not moving, and why)\n", stalls.len());
    for stall in stalls.iter().take(limit) {
        text.push_str(&format!("- {}: {}\n", stall.address, stall.reason));
    }
    if stalls.len() > limit {
        text.push_str(&format!(
            "… {} more; `kaos pleroma health` lists them all\n",
            stalls.len() - limit
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn god(root: &Path, agents: Value) -> God {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(
            root.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":agents}).to_string(),
        )
        .unwrap();
        God {
            id: "s1".into(),
            name: "Shop".into(),
            root: root.to_path_buf(),
            cwd: "/tmp".into(),
            universe: "origin".into(),
            beings: Vec::new(),
            links: Vec::new(),
            programs: Vec::new(),
            auto: false,
            held: false,
            open: false,
            updated: 0,
        }
    }

    #[test]
    fn each_stuck_being_is_named_with_what_it_waits_on() {
        let root = std::env::temp_dir().join(format!("kaos-stall-{}", crate::stamp()));
        let god = god(
            &root,
            json!([
                {"id":0,"name":"Lead","manager":null,"status":"idle","queue":[],"paused":true},
                {"id":1,"name":"Maker","manager":0,"status":"idle","queue":["build it"]},
                {"id":2,"name":"Asker","manager":0,"status":"awaiting confirmation","queue":[]},
                {"id":3,"name":"Broken","manager":null,"status":"failed","queue":[],"parked":[{"charge":"x"}],"parked_reason":"failed 3 times: timed out"},
                {"id":4,"name":"Flaky","manager":null,"status":"idle","queue":["again"],"dispatch_retries":2},
                {"id":5,"name":"Fine","manager":null,"status":"idle","queue":["in line"]}
            ]),
        );
        let stalls = diagnose(&god, true, crate::stamp());
        let said = |name: &str| {
            stalls
                .iter()
                .find(|stall| stall.address == format!("Shop/{name}"))
                .map(|stall| stall.reason.clone())
        };
        assert!(
            said("Maker")
                .unwrap()
                .contains("under Lead which is paused"),
            "{stalls:?}"
        );
        assert!(said("Asker").unwrap().contains("confirmation"));
        assert!(said("Broken").unwrap().contains("parked: failed 3 times"));
        assert!(said("Flaky").unwrap().contains("failed 2 time(s)"));
        assert_eq!(said("Fine"), None, "a being simply in line is not stalled");
        assert_eq!(said("Lead"), None, "nothing queued, nothing waiting");
        let unhosted = diagnose(&god, false, crate::stamp());
        assert!(unhosted
            .iter()
            .any(|stall| stall.address == "Shop/Fine" && stall.reason.contains("nothing hosts")));
        assert!(render(&[&god], true, crate::stamp(), 2).contains("… 2 more"));
        // Each reason carries its cause, and the one fix that cause names.
        let of = |name: &str| {
            stalls
                .iter()
                .find(|stall| stall.address == format!("Shop/{name}"))
                .unwrap()
        };
        assert_eq!(
            of("Maker").cause,
            Cause::Holder {
                id: 0,
                name: "Lead".into(),
                hold: Hold::Paused
            }
        );
        assert_eq!(of("Maker").fix(), Fix::Resume { being: 0 });
        assert_eq!(
            (
                of("Maker").god.as_str(),
                of("Maker").being,
                of("Maker").queued
            ),
            ("s1", 1, 1)
        );
        assert_eq!(of("Asker").fix(), Fix::Open);
        assert!(
            matches!(&of("Broken").cause, Cause::Parked { charges: 1, why } if why.starts_with("failed 3 times"))
        );
        assert_eq!(
            of("Broken").fix(),
            Fix::Revive {
                address: "Shop/Broken".into()
            }
        );
        assert_eq!(of("Flaky").cause, Cause::Retrying { retries: 2 });
        assert_eq!(of("Flaky").fix(), Fix::Wake);
        let fine = unhosted
            .iter()
            .find(|stall| stall.address == "Shop/Fine")
            .unwrap();
        assert_eq!(
            (fine.cause.clone(), fine.fix()),
            (Cause::Unhosted, Fix::Raise)
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_held_holder_is_revived_and_a_muted_god_released() {
        let root = std::env::temp_dir().join(format!("kaos-stall-held-{}", crate::stamp()));
        let mut god = god(
            &root,
            json!([
                {"id":0,"name":"Lead","manager":null,"status":"idle","queue":[],"held":true},
                {"id":1,"name":"Maker","manager":0,"status":"idle","queue":["build it"]},
                {"id":2,"name":"Solo","manager":null,"status":"idle","queue":["x"]}
            ]),
        );
        let stalls = diagnose_in(&god, true, crate::stamp(), None);
        let maker = stalls.iter().find(|stall| stall.being == 1).unwrap();
        assert_eq!(
            maker.fix(),
            Fix::Revive {
                address: "Shop/Lead".into()
            },
            "the holder is raised, not the waiter"
        );
        assert!(
            stalls.iter().all(|stall| stall.being != 2),
            "nothing holds Solo"
        );
        god.held = true;
        let muted = diagnose_in(&god, true, crate::stamp(), None);
        let solo = muted.iter().find(|stall| stall.being == 2).unwrap();
        assert_eq!(
            (solo.cause.clone(), solo.fix()),
            (Cause::Muted, Fix::Release)
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_being_whose_time_stands_still_is_stalled_by_the_frozen_clock() {
        use crate::time::{chain, Change, Rate, Time};
        let root = std::env::temp_dir().join(format!("kaos-stall-frozen-{}", crate::stamp()));
        let god = god(
            &root,
            json!([
                {"id":0,"name":"Lead","manager":null,"status":"idle","queue":[]},
                {"id":1,"name":"Maker","manager":0,"status":"idle","queue":["build it"]},
                {"id":2,"name":"Idle","manager":0,"status":"idle","queue":[]}
            ]),
        );
        let now = crate::stamp();
        let mut time = Time::default();
        time.alter(
            &chain(Some("origin"), None, &[]),
            &Change::Dilate(Rate { num: 2, den: 1 }),
            now - 60_000,
        );
        time.alter(
            &chain(Some("origin"), Some("s1"), &[]),
            &Change::Freeze,
            now - 30_000,
        );
        let watch = Watch::new(time, "origin", "s1");
        let stalls = diagnose_in(&god, true, now, Some(&watch));
        assert_eq!(stalls.len(), 1, "only a being with work waits: {stalls:?}");
        assert_eq!(
            stalls[0].cause,
            Cause::Frozen {
                by: Scope::Archon("s1".into())
            }
        );
        assert_eq!(stalls[0].fix(), Fix::Thaw(Scope::Archon("s1".into())));
        assert!(
            stalls[0].reason.contains("archon s1 is frozen"),
            "{}",
            stalls[0].reason
        );
        // Merely dilated, it is simply in line.
        let mut running = Time::default();
        running.alter(
            &chain(Some("origin"), None, &[]),
            &Change::Dilate(Rate { num: 2, den: 1 }),
            now - 60_000,
        );
        assert!(
            diagnose_in(&god, true, now, Some(&Watch::new(running, "origin", "s1"))).is_empty()
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
