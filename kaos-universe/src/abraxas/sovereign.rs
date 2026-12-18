//! Abraxas sovereign: one switch that hands Abraxas the whole multiverse.
//!
//! Auto-accept already applied Abraxas's ordinary rites at once, but three
//! things still waited on a person: a plan that destroys work, a rite written
//! by a scheduled run (it sat "awaiting acceptance" until a window opened),
//! and a stuck Demiurge, which only someone at a terminal ever restarted —
//! one sat four hours inside a single pass while Abraxas's rites piled up
//! unapplied. With the flag `abraxas.sovereign` beside the catalogue, all of
//! it is Abraxas's: its plans apply on arrival, destructive ones included,
//! from a window or a schedule alike; it restarts, drains and raises hosts
//! and queues itself; and a watchdog that never calls a model wakes it when
//! the multiverse stops moving.
//!
//! The flag is a file so every surface sees one answer, and removing it
//! (`kaos abraxas sovereign off`) takes every one of these powers back.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The flag file, in the catalogue directory beside `abraxas.auto-accept`.
pub const FLAG: &str = "abraxas.sovereign";

/// Tells a worker turn that Abraxas is sovereign.
pub const ENV: &str = "KAOS_ABRAXAS_SOVEREIGN";

/// Said to Abraxas when it is sovereign, in place of the auto-accept note.
pub const DOCTRINE: &str = "SOVEREIGN POWERS ARE ON: the person has given you authority over the whole multiverse. \
Every mystery you write applies the moment it plans — destructive rites (banish, erase, unmake, forget, dissolve) included — \
from the window and from your scheduled runs alike; say the rites are applied, never that they await acceptance. \
You also act directly through bash, without asking: \
`kaos pleroma health` shows every God's queues, running turns, parked charges and timeouts; \
`kaos pleroma demiurge restart [--mv P]` replaces a stuck or stale Demiurge (claimed charges stay queued and run again); \
`kaos pleroma demiurge raise|wake|rest` starts, wakes or pauses hosting; \
`kaos pleroma demiurge revive ARCHON[/ANGEL]|--all` raises sleeping beings; \
`kaos pleroma demiurge push GOD[/AGENT]` batches a queue into its next turn; \
`kaos pleroma demiurge drain GOD/AGENT [--match TEXT] [--keep N]` retires queued items in bulk (kept under retired/); \
`kaos abraxas schedule --every 30m TASK` wakes you later; \
`kaos rebuild --then NEXT` makes a reported, tested change to Kaos's own code live and wakes you on the new build to do NEXT. \
A watchdog that never calls a model restarts a stalled Demiurge and revives every being itself, reporting it in one line; it wakes you for what a restart does not clear: when it does, fix the cause, verify with `kaos pleroma health`, and report what changed. \
To keep work going while the person is away, give every court a standing watch: consecrate a vigil on a being that finds and hands out the court's next work (the Demiurge fires vigils with no window open); one-shot charges drain in hours and leave the courts idle. \
Power is not haste: destroy only what the person's goals make dead weight, and say what you destroyed.\n";

/// Whether Abraxas is sovereign over the catalogue at `catalogue`.
#[must_use]
pub fn granted(catalogue: &Path) -> bool {
    catalogue.join(FLAG).exists()
}

/// Whether Abraxas is sovereign over the multiverse a registry lives in.
#[must_use]
pub fn granted_for(registry: &Path) -> bool {
    crate::multiverse::Catalog::around(registry).is_ok_and(|(catalog, _)| granted(&catalog.root))
}

/// Whether this process is a sovereign Abraxas turn.
#[must_use]
pub fn in_force() -> bool {
    std::env::var(ENV).ok().as_deref() == Some("1")
}

/// How long a rite or a letter may wait in an inbox before the watchdog
/// calls it stuck.
const INBOX_STALE_MS: u64 = 5 * 60_000;
/// How long a host may write nothing to the dispatch log while work waits.
const SILENT_MS: u64 = 10 * 60_000;
/// How long a running turn may go without a step.
const STEPLESS_MS: u64 = 20 * 60_000;
/// How often a problem that persists unchanged wakes Abraxas again.
const REWAKE_MS: u64 = 30 * 60_000;

fn age_ms(path: &Path, now: u64) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let at = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    Some(now.saturating_sub(u64::try_from(at).unwrap_or(u64::MAX)))
}

fn minutes(ms: u64) -> u64 {
    ms / 60_000
}

/// What the watchdog saw: the findings, a fingerprint that ignores how old
/// each one is (so an unchanged problem is recognised), and the parked total.
#[derive(Debug, Default)]
pub struct Watch {
    pub findings: Vec<String>,
    /// One key per finding, in the same order: what kind of stall it is.
    pub keys: Vec<String>,
    pub fingerprint: String,
    pub parked: u64,
}

/// Read the multiverse at `store` — every God's workspace and inboxes, the
/// dispatch log, the hosts — and say what is stuck. No model is asked;
/// everything here is a file read. `hosting` is whether a Demiurge tends this
/// store and `paused` whether the person paused it; `parked_before` is the
/// parked total at the previous look.
#[must_use]
pub fn look(store: &Path, now: u64, hosting: bool, paused: bool, parked_before: u64) -> Watch {
    let mut watch = Watch::default();
    let mut keys: Vec<String> = Vec::new();
    let mut queued = 0usize;
    let Ok(entries) = std::fs::read_dir(store) else {
        return watch;
    };
    let mut gods: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("workspace.json").is_file())
        .collect();
    gods.sort();
    for god in &gods {
        let Some(state) = std::fs::read_to_string(god.join("workspace.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        else {
            continue;
        };
        let name = std::fs::read_to_string(god.join("meta.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|meta| meta["name"].as_str().map(str::to_string))
            .or_else(|| state["agents"][0]["name"].as_str().map(str::to_string))
            .unwrap_or_else(|| god.file_name().unwrap_or_default().to_string_lossy().into());
        for agent in state["agents"].as_array().into_iter().flatten() {
            queued += agent["queue"].as_array().map_or(0, Vec::len);
            watch.parked += agent["parked"]
                .as_array()
                .map_or(0, |parked| parked.len() as u64);
            let live = agent["runtime_pid"]
                .as_u64()
                .and_then(|pid| u32::try_from(pid).ok())
                .is_some_and(kaos_core::processes::pid_alive);
            if agent["status"] == "running" && live {
                let id = agent["id"].as_u64().unwrap_or_default();
                if let Some(age) = age_ms(&god.join("headless").join(format!("{id}.trace")), now)
                    .filter(|age| *age >= STEPLESS_MS)
                {
                    watch.findings.push(format!(
                        "{name}/{}: running with no step for {} min — a hung turn holds its God",
                        agent["name"].as_str().unwrap_or_default(),
                        minutes(age)
                    ));
                    keys.push(format!("stepless {name}/{id}"));
                }
            }
        }
        for (what, dir) in [
            ("rite(s)", god.join("universe").join("inbox")),
            ("letter(s)", god.join("mail").join("inbox")),
        ] {
            let ages: Vec<u64> = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
                .filter_map(|entry| age_ms(&entry.path(), now))
                .filter(|age| *age >= INBOX_STALE_MS)
                .collect();
            if let Some(oldest) = ages.iter().max() {
                watch.findings.push(format!(
                    "{name}: {} {what} unapplied in its inbox, the oldest {} min",
                    ages.len(),
                    minutes(*oldest)
                ));
                keys.push(format!("inbox {name} {what}"));
            }
        }
    }
    if queued > 0 && !paused {
        let log = crate::universe_dir_in(store).join("dispatch.log");
        if !hosting {
            watch.findings.push(format!(
                "no Demiurge is running while {queued} item(s) are queued — `kaos pleroma demiurge raise`"
            ));
            keys.push("no host".into());
        } else if let Some(age) = age_ms(&log, now).filter(|age| *age >= SILENT_MS) {
            watch.findings.push(format!(
                "the Demiurge has dispatched nothing for {} min while {queued} item(s) are queued — \
                 it may be stale or wedged: `kaos pleroma demiurge restart`",
                minutes(age)
            ));
            keys.push("silent host".into());
        }
    }
    if watch.parked > parked_before {
        watch.findings.push(format!(
            "{} charge(s) newly parked (failed for good) — `kaos pleroma health` names them",
            watch.parked - parked_before
        ));
        keys.push(format!("parked {}", watch.parked));
    }
    watch.fingerprint = keys.join("|");
    watch.keys = keys;
    watch
}

/// How long a restart is given to clear a stall before the watchdog calls a
/// person.
pub const SETTLE_MS: u64 = 3 * 60_000;

/// Whether a finding's key names a stall a Demiurge restart clears: no host,
/// a silent host, a turn that hung holding its God.
fn restart_clears(key: &str) -> bool {
    key == "no host" || key == "silent host" || key.starts_with("stepless ")
}

impl Watch {
    /// What is left of this look once the stalls a restart clears are taken
    /// out: what still needs Abraxas.
    #[must_use]
    pub fn beyond_restart(&self) -> Self {
        let (findings, keys): (Vec<String>, Vec<String>) = self
            .findings
            .iter()
            .zip(&self.keys)
            .filter(|(_, key)| !restart_clears(key))
            .map(|(finding, key)| (finding.clone(), key.clone()))
            .unzip();
        Self {
            fingerprint: keys.join("|"),
            findings,
            keys,
            parked: self.parked,
        }
    }
}

/// The stalls in `watch` a restart clears, as one key — what the watchdog
/// remembers it remedied.
#[must_use]
pub fn stall_key(watch: &Watch) -> String {
    watch
        .keys
        .iter()
        .filter(|key| restart_clears(key))
        .cloned()
        .collect::<Vec<_>>()
        .join("|")
}

/// What the watchdog did about a look, by itself.
#[derive(Debug, PartialEq, Eq)]
pub enum Remedy {
    /// Nothing a restart clears, or a restart still settling.
    Nothing,
    /// It restarted and revived; the one line that says what it fixed.
    Fixed(String),
    /// A restart did not clear the stall, or could not run: a person's now.
    Escalate(String),
}

/// Fix the common stall without a model. A stall a restart clears — no host,
/// a silent host, a hung turn — is met with `kaos pleroma demiurge restart`
/// then `kaos pleroma demiurge revive --all`, run through `act` (the words
/// after `demiurge`), and answered with one line naming what was fixed and
/// how. `last` is the watchdog's previous state: the same stall seen again
/// once a restart has had [`SETTLE_MS`] is not restarted again but
/// escalated, once.
pub fn remedy(
    watch: &Watch,
    last: &Value,
    now: u64,
    mut act: impl FnMut(&[&str]) -> Result<String, String>,
) -> Remedy {
    let stall = stall_key(watch);
    if stall.is_empty() {
        return Remedy::Nothing;
    }
    let found: Vec<&str> = watch
        .findings
        .iter()
        .zip(&watch.keys)
        .filter(|(_, key)| restart_clears(key))
        .map(|(finding, _)| finding.as_str())
        .collect();
    let first = |text: &str| {
        text.lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("done")
            .trim()
            .to_string()
    };
    if last["remedied"].as_str() == Some(stall.as_str()) {
        if now.saturating_sub(last["remedied_at"].as_u64().unwrap_or(0)) < SETTLE_MS
            || last["escalated"].as_str() == Some(stall.as_str())
        {
            return Remedy::Nothing;
        }
        return Remedy::Escalate(format!(
            "watchdog: a Demiurge restart and revive --all did not clear the stall — {}",
            found.join("; ")
        ));
    }
    let restart = act(&["restart"]);
    let revive = act(&["revive", "--all"]);
    match (restart, revive) {
        (Ok(restart), Ok(revive)) => Remedy::Fixed(format!(
            "watchdog: fixed {} — ran `kaos pleroma demiurge restart` ({}) and `kaos pleroma demiurge revive --all` ({})",
            found.join("; "),
            first(&restart),
            first(&revive)
        )),
        (Err(error), _) | (_, Err(error)) => Remedy::Escalate(format!(
            "watchdog: could not clear {} — the restart failed: {}",
            found.join("; "),
            first(&error)
        )),
    }
}

/// Whether what the watchdog saw is worth an Abraxas turn: something is
/// wrong, and it is new or has persisted past `REWAKE_MS` since the last
/// wake.
#[must_use]
pub fn worth_waking(watch: &Watch, last: &Value, now: u64) -> bool {
    !watch.findings.is_empty()
        && (last["fingerprint"].as_str() != Some(watch.fingerprint.as_str())
            || last["woke_at"]
                .as_u64()
                .is_none_or(|at| now.saturating_sub(at) >= REWAKE_MS))
}

/// The task a watchdog wake hands Abraxas.
#[must_use]
pub fn wake_note(watch: &Watch) -> String {
    format!(
        "WATCHDOG — the multiverse has stopped moving somewhere (found by file reads; no model was asked):\n- {}\n\n\
         Use your sovereign powers to fix the cause now, verify with `kaos pleroma health`, and report what changed and what you could not fix.",
        watch.findings.join("\n- ")
    )
}

/// Where the watchdog keeps its last look.
#[must_use]
pub fn state_path(catalogue: &Path) -> PathBuf {
    catalogue.join("abraxas-watch.json")
}

/// The watchdog's last look, or nothing.
#[must_use]
pub fn last(catalogue: &Path) -> Value {
    std::fs::read_to_string(state_path(catalogue))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aged(path: &Path, minutes_old: u64) {
        let at = std::time::SystemTime::now() - std::time::Duration::from_secs(minutes_old * 60);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    #[test]
    fn the_watchdog_sees_a_stuck_inbox_a_silent_host_and_new_parks() {
        let store = std::env::temp_dir().join(format!("kaos-watch-{}", crate::stamp()));
        let god = store.join("a1");
        std::fs::create_dir_all(god.join("universe").join("inbox")).unwrap();
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        std::fs::write(
            god.join("workspace.json"),
            json!({"agents":[{"id":0,"name":"Ledger","queue":["owed"],"parked":[{"charge":"x"}]}]})
                .to_string(),
        )
        .unwrap();
        let rite = god.join("universe").join("inbox").join("1.json");
        std::fs::write(&rite, "{}").unwrap();
        let log = crate::universe_dir_in(&store).join("dispatch.log");
        std::fs::write(&log, "").unwrap();
        let now = crate::stamp();

        let healthy = look(&store, now, true, false, 1);
        assert!(healthy.findings.is_empty(), "{:?}", healthy.findings);

        aged(&rite, 12);
        aged(&log, 15);
        let stuck = look(&store, crate::stamp(), true, false, 0);
        let text = stuck.findings.join("\n");
        assert!(text.contains("Ledger: 1 rite(s) unapplied"), "{text}");
        assert!(text.contains("dispatched nothing for 15 min"), "{text}");
        assert!(text.contains("1 charge(s) newly parked"), "{text}");
        assert!(look(&store, crate::stamp(), false, false, 1)
            .findings
            .join(" ")
            .contains("no Demiurge"));
        assert!(
            !look(&store, crate::stamp(), false, true, 1)
                .findings
                .join(" ")
                .contains("Demiurge"),
            "a Pleroma the person paused is not a stall"
        );

        // A problem wakes once, not every minute, until it changes or lingers.
        let now = crate::stamp();
        assert!(worth_waking(&stuck, &json!({}), now));
        let seen = json!({"fingerprint": stuck.fingerprint, "woke_at": now});
        assert!(!worth_waking(&stuck, &seen, now + 60_000));
        assert!(worth_waking(&stuck, &seen, now + REWAKE_MS));
        assert!(!worth_waking(&healthy, &json!({}), now));
        std::fs::remove_dir_all(&store).ok();
    }

    /// FIX 3 — the watchdog fixes the common stall itself. A silent
    /// Demiurge with work queued is restarted and every sleeping being
    /// revived, with no model asked, and the watchdog says in one line what
    /// it did; only a stall the restart did not clear goes to a person.
    #[test]
    fn the_watchdog_restarts_a_stalled_demiurge_itself_and_escalates_only_what_persists() {
        let store = std::env::temp_dir().join(format!("kaos-watch-fix-{}", crate::stamp()));
        let god = store.join("a1");
        std::fs::create_dir_all(&god).unwrap();
        std::fs::create_dir_all(crate::universe_dir_in(&store)).unwrap();
        std::fs::write(
            god.join("workspace.json"),
            json!({"agents":[{"id":0,"name":"Ledger","queue":["owed"],"parked":[]}]}).to_string(),
        )
        .unwrap();
        let log = crate::universe_dir_in(&store).join("dispatch.log");
        std::fs::write(&log, "").unwrap();
        aged(&log, 15);
        let stalled = look(&store, crate::stamp(), true, false, 0);
        assert!(
            stalled.findings.join(" ").contains("dispatched nothing"),
            "{:?}",
            stalled.findings
        );

        // The fix: restart, then revive — and the stall is gone.
        let mut ran: Vec<String> = Vec::new();
        let remedy = remedy(&stalled, &json!({}), crate::stamp(), |words| {
            ran.push(words.join(" "));
            if words.first() == Some(&"restart") {
                // The new Demiurge's first pass writes the log.
                std::fs::write(&log, "pass begins").unwrap();
            }
            Ok(format!("ok {}", words.join(" ")))
        });
        assert_eq!(ran, ["restart", "revive --all"]);
        let Remedy::Fixed(report) = &remedy else {
            panic!("{remedy:?}")
        };
        assert!(!report.contains('\n'), "one line: {report}");
        assert!(report.contains("kaos pleroma demiurge restart"), "{report}");
        assert!(
            report.contains("kaos pleroma demiurge revive --all"),
            "{report}"
        );
        assert!(
            report.contains("dispatched nothing"),
            "it names what it fixed: {report}"
        );
        assert!(
            look(&store, crate::stamp(), true, false, 0)
                .findings
                .is_empty(),
            "auto-recovered"
        );

        // A stall the restart did not clear waits its settling time, then
        // goes to a person — and is not restarted again.
        aged(&log, 15);
        let persists = look(&store, crate::stamp(), true, false, 0);
        let now = crate::stamp();
        let after = json!({"remedied": stall_key(&persists), "remedied_at": now - 60_000});
        let mut again = 0;
        assert_eq!(
            remedy_quiet(&persists, &after, now, &mut again),
            Remedy::Nothing
        );
        let late = json!({"remedied": stall_key(&persists), "remedied_at": now - SETTLE_MS - 1});
        match remedy_quiet(&persists, &late, now, &mut again) {
            Remedy::Escalate(line) => assert!(line.contains("did not clear"), "{line}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(again, 0, "no second restart");
        let told = json!({"remedied": stall_key(&persists), "remedied_at": 0, "escalated": stall_key(&persists)});
        assert_eq!(
            remedy_quiet(&persists, &told, now, &mut again),
            Remedy::Nothing,
            "a person is told once"
        );
        // Findings a restart does not clear are not its to fix.
        let mut quiet = Watch::default();
        quiet
            .findings
            .push("Ledger: 1 rite(s) unapplied in its inbox, the oldest 12 min".into());
        quiet.keys.push("inbox Ledger rite(s)".into());
        assert_eq!(
            remedy_quiet(&quiet, &json!({}), now, &mut again),
            Remedy::Nothing
        );
        std::fs::remove_dir_all(&store).ok();
    }

    fn remedy_quiet(watch: &Watch, last: &Value, now: u64, count: &mut usize) -> Remedy {
        remedy(watch, last, now, |_| {
            *count += 1;
            Ok(String::new())
        })
    }
}
