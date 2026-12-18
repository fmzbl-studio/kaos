//! The Demiurge under Abraxas's hand.
//!
//! The Demiurge is the background host (`kaos pleroma run`): the process that
//! keeps a Pleroma turning with no window open. Abraxas stands above it, but
//! could only reach it the long way round — propose a `resume` rite, wait for
//! a person to accept it, and hope something was hosting the Pleroma when it
//! landed. Asked to "start it" or "wake the sleepers", it queued work and
//! reported it queued.
//!
//! `kaos pleroma demiurge` is the direct line. It raises the Demiurge for one
//! Pleroma (unpausing it and starting or waking its host), and raises sleeping
//! beings — paused, held, failed, stopped — in place, with the same headless
//! write the host itself performs when an accepted `resume` lands. It only
//! ever STARTS things or lets a host rest; ending beings stays behind a
//! window, for the reason [`crate::workspace`] gives.
//!
//! Every verb answers with what is true afterwards, read back from disk, so a
//! caller never has to describe a queued being as working.

use crate::{
    cosmos::{Being, Cosmos, God},
    host::{self, Scope},
    multiverse::{Catalog, Multiverse},
    rite::Rite,
};
use std::fmt::Write as _;
use std::path::Path;
mod queue;

/// The verbs, as a person or Abraxas reads them.
pub const USAGE: &str = "\
kaos pleroma demiurge [--mv P]                 what hosts P, and who in it sleeps
kaos pleroma demiurge raise [--mv P]           unpause P and start its Demiurge, or wake it
kaos pleroma demiurge wake                     make every running Demiurge pass now
kaos pleroma demiurge revive ARCHON[/ANGEL]    raise that sleeping being now (an Archon: all of its)
kaos pleroma demiurge revive --all [--mv P]    raise every sleeping being in P, then its Demiurge
kaos pleroma demiurge push GOD[/AGENT]        push all queued tasks together, one batch per agent
kaos pleroma demiurge push GOD --next         take one item per agent in its next turn
kaos pleroma demiurge push GOD --count N      take up to N items per agent together
  --agent ID_OR_NAME (repeatable) selects agents; --all instead of GOD selects every God
kaos pleroma demiurge drain GOD/AGENT          retire every queued item of that agent (saved under retired/)
kaos pleroma demiurge drain GOD/AGENT --match TEXT  retire only queued items containing TEXT
  --keep N leaves the first N queued items; --agent ID_OR_NAME (repeatable) selects more agents
kaos pleroma demiurge rest [--mv P]            pause P and let its Demiurge stop; queues wait intact
kaos pleroma demiurge restart [--mv P]         replace P's Demiurge with a fresh one now (a stuck or stale host)";

/// Whether a being is asleep: something stopped it, rather than it simply
/// having nothing to do.
#[must_use]
pub fn sleeping(being: &Being) -> bool {
    being.paused
        || being.held
        || matches!(
            being.status.as_str(),
            "failed" | "paused" | "stopped" | "interrupted"
        )
}

/// The Pleroma a demiurge command acts on: the one named, else the one this
/// Abraxas turn is scoped to, else the open one.
fn target(catalog: &Catalog, selector: Option<&str>) -> Result<Multiverse, String> {
    if let Some(selector) = selector.filter(|s| !s.trim().is_empty()) {
        return catalog.resolve(selector);
    }
    if let Some(registry) = std::env::var_os(kaos_agent::inference::SCOPE_ENV) {
        if let Ok((_, scoped)) = Catalog::around(Path::new(&registry)) {
            return Ok(scoped);
        }
    }
    Ok(catalog.open_one())
}

/// The running hosts that tend `multiverse` in the active root: scoped to it
/// by id or name, or to everything.
#[must_use]
pub fn tending(catalog: &Catalog, multiverse: &Multiverse) -> Vec<kaos_core::processes::Record> {
    let root = crate::root::Root::active();
    host::running()
        .into_iter()
        .filter(|record| host::root_of(&record.argv) == root)
        .filter(|record| match Scope::of(&record.argv).multiverse {
            None => true,
            Some(selector) => catalog
                .resolve(&selector)
                .is_ok_and(|named| named.id == multiverse.id),
        })
        .collect()
}

/// The Archons whose home is `multiverse`.
fn gods_of(catalog: &Catalog, multiverse: &Multiverse) -> Result<Vec<std::sync::Arc<God>>, String> {
    let registry = multiverse.registry()?;
    let cosmos = Cosmos::read_in(&crate::god_store(), &registry);
    Ok(cosmos
        .gods
        .into_iter()
        .filter(|god| catalog.home_of(&god.id).id == multiverse.id)
        .collect())
}

/// How deep a being sits under agent 0. Managers are raised before the
/// beings under them, because a held manager holds its whole branch.
fn depth(god: &God, being: &Being) -> usize {
    let mut depth = 0;
    let mut next = being.manager;
    while let Some(id) = next {
        depth += 1;
        if depth > god.beings.len() {
            break; // a cycle; `workspace::resume` names it
        }
        next = god
            .beings
            .iter()
            .find(|b| b.id == id)
            .and_then(|b| b.manager);
    }
    depth
}

/// Run one `demiurge` verb. `words[0]` is the verb (empty for status).
///
/// # Errors
///
/// Returns a message when the Pleroma cannot be resolved, a named being does
/// not exist, or nothing could be raised.
pub fn command(words: &[String], multiverse: Option<&str>) -> Result<String, String> {
    let all = words.iter().any(|word| word == "--all");
    let words: Vec<String> = words
        .iter()
        .filter(|word| *word != "--all")
        .cloned()
        .collect();
    let verb = words.first().map_or("", String::as_str);
    const VERBS: &[&str] = &[
        "",
        "status",
        "state",
        "raise",
        "start",
        "up",
        "resume",
        "wake",
        "pass",
        "now",
        "revive",
        "raise-beings",
        "rouse",
        "rest",
        "stop",
        "pause",
        "sleep",
        "push",
        "drain",
        "restart",
    ];
    if matches!(verb, "help" | "--help" | "-h") {
        return Ok(USAGE.into());
    }
    if !VERBS.contains(&verb) {
        return Err(format!("no demiurge verb {verb:?}\n{USAGE}"));
    }
    let mut catalog = Catalog::open()?;
    match verb {
        "" | "status" | "state" => status(&catalog, &target(&catalog, multiverse)?),
        "raise" | "start" | "up" | "resume" => {
            let mv = target(&catalog, multiverse)?;
            raise(&mut catalog, &mv)
        }
        "wake" | "pass" | "now" => {
            host::wake(&crate::god_store());
            let running = host::running().len();
            Ok(if running == 0 {
                "no Demiurge is running; `kaos pleroma demiurge raise` starts one".into()
            } else {
                format!("woke {running} Demiurge(s): they pass now instead of after their sleep")
            })
        }
        "revive" | "raise-beings" | "rouse" => {
            let mv = target(&catalog, multiverse)?;
            let selector = words.get(1..).unwrap_or_default().join(" ");
            if selector.trim().is_empty() && !all {
                return Err(format!(
                    "name a being (ARCHON or ARCHON/ANGEL) or pass --all\n{USAGE}"
                ));
            }
            revive(&mut catalog, &mv, (!all).then_some(selector.trim()))
        }
        "push" => {
            let mv = target(&catalog, multiverse)?;
            queue::push(&mut catalog, &mv, &words[1..], all)
        }
        "restart" => {
            let mv = target(&catalog, multiverse)?;
            restart(&mut catalog, &mv)
        }
        "drain" => {
            if all {
                return Err("a drain names its agents; --all is not accepted".into());
            }
            let mv = target(&catalog, multiverse)?;
            queue::drain(&catalog, &mv, &words[1..])
        }
        "rest" | "stop" | "pause" | "sleep" => {
            let mv = target(&catalog, multiverse)?;
            rest(&mut catalog, &mv)
        }
        _ => unreachable!("verbs are checked above"),
    }
}

fn status(catalog: &Catalog, mv: &Multiverse) -> Result<String, String> {
    let hosts = tending(catalog, mv);
    let mut out = format!("Pleroma {} ({})\n", mv.name, mv.id);
    let _ = writeln!(
        out,
        "paused: {}",
        if catalog.is_paused(mv) {
            "yes — nothing hosts it until raised"
        } else {
            "no"
        }
    );
    if hosts.is_empty() {
        out.push_str("Demiurge: none running\n");
    }
    for record in &hosts {
        let _ = writeln!(
            out,
            "Demiurge: {} · {} · pid {}",
            record.id,
            Scope::of(&record.argv).describe(),
            record.pid
        );
    }
    let mut sleepers = Vec::new();
    let mut queued = 0;
    for god in gods_of(catalog, mv)? {
        queued += god.beings.iter().map(|b| b.queued).sum::<usize>();
        for being in god.beings.iter().filter(|b| sleeping(b)) {
            sleepers.push(format!(
                "  {}/{} ({}) · {}{}{}",
                god.name,
                being.name,
                being.id,
                being.status,
                if being.paused { " · paused" } else { "" },
                if being.held { " · held" } else { "" },
            ));
        }
    }
    let _ = writeln!(out, "queued messages: {queued}");
    if sleepers.is_empty() {
        out.push_str("sleeping beings: none\n");
    } else {
        let _ = writeln!(out, "sleeping beings: {}", sleepers.len());
        for line in sleepers {
            out.push_str(&line);
            out.push('\n');
        }
    }
    Ok(out)
}

/// Unpause `mv` and make sure a Demiurge tends it: wake the one that does,
/// or start a sequential one. Sequential is what the window's own resume
/// chooses for a Pleroma it is not showing, so a window that reconciles its
/// hosts later keeps this one rather than stopping it.
fn raise(catalog: &mut Catalog, mv: &Multiverse) -> Result<String, String> {
    let was_paused = catalog.is_paused(mv);
    catalog.resume(mv)?;
    let store = crate::god_store();
    let hosts = tending(catalog, mv);
    if let Some(record) = hosts.first() {
        host::wake(&store);
        let older = crate::command::kaos_binary()
            .is_ok_and(|binary| crate::build::stale(record.pid, &binary));
        return Ok(format!(
            "{}Demiurge {} already tends {} — woken to pass now{}",
            if was_paused { "unpaused; " } else { "" },
            record.id,
            mv.name,
            if older {
                "; it runs an older kaos and hands over to the new one when its current turns end"
            } else {
                ""
            }
        ));
    }
    kaos_agent::inference::set_scope_sequential(&mv.root, true)?;
    let scope = Scope {
        multiverse: Some(mv.id.clone()),
        universe: None,
        parallel: false,
    };
    let cwd = match crate::root::Root::active().workdir() {
        Some(project) => project,
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let every = std::time::Duration::from_secs(host::EVERY);
    let record = kaos_core::processes::spawn_detached(
        &crate::command::kaos_binary()?,
        &host::argv(&scope, every),
        &cwd,
        &format!("{} · {}", host::LABEL, scope.describe()),
        &[],
    )?;
    Ok(format!(
        "{}Demiurge raised for {}: {} (pid {}), passing every {}s",
        if was_paused { "unpaused; " } else { "" },
        mv.name,
        record.id,
        record.pid,
        every.as_secs()
    ))
}

/// Raise sleeping beings now. In a closed Archon the write happens here,
/// under its writer lock when that lock can be taken, and in place even
/// when it cannot — the same headless write a host performs for an
/// accepted `resume`, because a Resume left in the holder's inbox applies
/// only on its next frame or pass, which is how failed workers stayed
/// failed while a raise was claimed. Only a write the workspace refuses is
/// left in the holder's inbox, and the answer says so. Then the Demiurge
/// is raised so the revived beings' queues actually run.
fn revive(
    catalog: &mut Catalog,
    mv: &Multiverse,
    selector: Option<&str>,
) -> Result<String, String> {
    let gods = gods_of(catalog, mv)?;
    let (god_part, being_part) = match selector {
        Some(text) => match text.split_once('/') {
            Some((god, being)) => (Some(god.trim()), Some(being.trim())),
            None => (Some(text), None),
        },
        None => (None, None),
    };
    let chosen: Vec<&std::sync::Arc<God>> = match god_part {
        Some(name) => {
            let lowered = name.to_lowercase();
            let found = gods
                .iter()
                .find(|god| god.id == name || god.name.to_lowercase() == lowered)
                .or_else(|| {
                    gods.iter()
                        .find(|god| god.name.to_lowercase().starts_with(&lowered))
                })
                .ok_or_else(|| format!("no Archon {name:?} in {}", mv.name))?;
            vec![found]
        }
        None => gods.iter().collect(),
    };
    let mut lines = Vec::new();
    let mut raised = 0usize;
    for god in chosen {
        raised += revive_god(god, being_part, &mut lines)?;
    }
    if lines.is_empty() {
        return Ok(format!("nothing sleeps in {}", mv.name));
    }
    if raised > 0 {
        lines.push(raise(catalog, mv)?);
    }
    Ok(lines.join("\n"))
}

/// Raise the sleeping beings of one Archon (or the one named), managers
/// first, and answer how many were raised. Each outcome is a line.
fn revive_god(god: &God, being: Option<&str>, lines: &mut Vec<String>) -> Result<usize, String> {
    let mut beings: Vec<&Being> = match being {
        Some(name) => vec![god
            .being(name)
            .ok_or_else(|| format!("no being {name:?} in Archon {}", god.name))?],
        None => {
            // Asleep, or holding charges parked after their last failure.
            let mut asleep: Vec<&Being> = god
                .beings
                .iter()
                .filter(|b| sleeping(b) || crate::workspace::has_parked(&god.root, b.id))
                .collect();
            // A held God with no stopped being is held at its Power.
            if asleep.is_empty() && god.held {
                asleep.extend(god.being("0"));
            }
            asleep
        }
    };
    beings.sort_by_key(|being| depth(god, being));
    let lock = if god.open || beings.is_empty() {
        None
    } else {
        crate::workspace::Lock::acquire(&god.root).ok()
    };
    let mut raised = 0;
    for being in beings {
        let label = format!("{}/{}", god.name, being.name);
        let outcome = if lock.is_some() {
            crate::workspace::resume(&god.root, &being.id.to_string())
        } else {
            // The lock is held elsewhere — a window, or a Demiurge mid-turn —
            // but a Resume left in its inbox applies only on its next frame
            // or pass, which is how failed workers stayed failed while a
            // raise was claimed. So apply the same resume the lock would
            // have covered, here; only a write the workspace refuses falls
            // back to the holder's inbox, and the answer says so.
            crate::workspace::resume(&god.root, &being.id.to_string()).or_else(|error| {
                let rite = Rite::Resume {
                    god: god.id.clone(),
                    being: being.id.to_string(),
                };
                crate::delivery::post(&god.root.join("universe").join("inbox"), &[rite]).map(|()| {
                    format!(
                        "{error}; left a Resume for the {} holding {} to apply on its next {}",
                        if god.open { "window" } else { "host" },
                        god.name,
                        if god.open { "frame" } else { "pass" }
                    )
                })
            })
        };
        match outcome {
            Ok(answer) => {
                raised += 1;
                lines.push(format!("✔ {label}: {answer}"));
            }
            Err(error) => lines.push(format!("✘ {label}: {error}")),
        }
    }
    Ok(raised)
}

/// Pause `mv` and stop the Demiurges scoped to it alone. A host tending
/// every Pleroma is left running — it already skips a paused one — because
/// stopping it would stop Pleromas nobody asked about.
/// Replace the Demiurge tending `mv`: stop every host scoped to it, then
/// raise a fresh one, leaving the pause as it was. A host stuck inside a
/// pass never reaches the point where `rest` would let it go, and an old
/// binary keeps running old code until it is replaced. A claimed charge stays
/// queued until its turn settles, so an interrupted turn runs again.
fn restart(catalog: &mut Catalog, mv: &Multiverse) -> Result<String, String> {
    let mut out = String::new();
    for record in tending(catalog, mv) {
        if Scope::of(&record.argv).multiverse.is_none() {
            let _ = writeln!(out, "· {} tends every Pleroma; left running", record.id);
            continue;
        }
        match host::stop(&record.id) {
            Ok(()) => {
                let _ = writeln!(out, "✔ stopped Demiurge {} (pid {})", record.id, record.pid);
            }
            Err(error) => return Err(format!("{out}✘ {}: {error}", record.id)),
        }
    }
    if catalog.is_paused(mv) {
        let _ = write!(
            out,
            "{} is paused; `demiurge raise` starts it when wanted",
            mv.name
        );
        return Ok(out);
    }
    out.push_str(&raise(catalog, mv)?);
    Ok(out)
}

fn rest(catalog: &mut Catalog, mv: &Multiverse) -> Result<String, String> {
    catalog.pause(mv)?;
    let _ = kaos_agent::inference::set_scope_sequential(&mv.root, false);
    let mut out = format!("{} paused; queued work waits intact", mv.name);
    for record in tending(catalog, mv) {
        if Scope::of(&record.argv).multiverse.is_none() {
            let _ = write!(
                out,
                "\n· {} tends every Pleroma; it now skips this one",
                record.id
            );
            continue;
        }
        match host::stop(&record.id) {
            Ok(()) => {
                let _ = write!(out, "\n✔ stopped Demiurge {}", record.id);
            }
            Err(error) => {
                let _ = write!(out, "\n✘ {}: {error}", record.id);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn being(status: &str, paused: bool, held: bool) -> Being {
        Being {
            id: 1,
            name: "Scribe".into(),
            role: "worker".into(),
            manager: Some(0),
            task: String::new(),
            status: status.into(),
            model: String::new(),
            paused,
            held,
            queued: 0,
            runtime_pid: None,
            vigil: None,
            tokens: kaos_core::tokens::Usage::default(),
        }
    }

    #[test]
    fn stopped_beings_sleep_and_idle_or_working_ones_do_not() {
        assert!(sleeping(&being("failed", false, false)));
        assert!(sleeping(&being("stopped", false, false)));
        assert!(sleeping(&being("idle", true, false)));
        assert!(sleeping(&being("queued", false, true)));
        assert!(!sleeping(&being("idle", false, false)));
        assert!(!sleeping(&being("running", false, false)));
        assert!(!sleeping(&being("done", false, false)));
    }

    #[test]
    fn unknown_verbs_answer_with_the_usage() {
        let error = command(&["fly".into()], None).unwrap_err();
        assert!(error.contains("kaos pleroma demiurge raise"));
    }

    #[test]
    fn a_closed_archon_has_its_sleepers_raised_in_place_managers_first() {
        let store = std::env::temp_dir().join(format!("kaos-demiurge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store);
        std::fs::create_dir_all(&store).unwrap();
        let id = crate::host::found_god(&store, &store, "Tester").unwrap();
        let root = store.join(&id);
        let path = root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let power = state["agents"][0].clone();
        let mut scribe = power.clone();
        scribe["id"] = 1.into();
        scribe["name"] = "Scribe".into();
        scribe["manager"] = 0.into();
        scribe["status"] = "failed".into();
        scribe["last_prompt"] = "write the report".into();
        scribe["queue"] = serde_json::json!([]);
        state["agents"] = serde_json::json!([power, scribe]);
        state["agents"][0]["paused"] = true.into();
        state["agents"][0]["status"] = "paused".into();
        std::fs::write(&path, state.to_string()).unwrap();

        let mut beings: Vec<Being> = ["paused", "failed"]
            .iter()
            .enumerate()
            .map(|(i, status)| Being {
                id: i as u64,
                manager: (i > 0).then_some(0),
                name: if i == 0 {
                    "Tester".into()
                } else {
                    "Scribe".into()
                },
                paused: i == 0,
                ..being(status, false, false)
            })
            .collect();
        beings.reverse(); // the worker first: revive must still raise its manager first
        let god = God {
            id: id.clone(),
            name: "Tester".into(),
            root: root.clone(),
            cwd: store.clone(),
            universe: "origin".into(),
            beings,
            links: Vec::new(),
            programs: Vec::new(),
            auto: false,
            held: false,
            open: false,
            updated: 0,
        };
        let mut lines = Vec::new();
        assert_eq!(revive_god(&god, None, &mut lines).unwrap(), 2, "{lines:?}");
        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after["agents"][0]["paused"], false);
        assert_eq!(after["agents"][1]["status"], "queued");
        assert_eq!(after["agents"][1]["queue"][0], "write the report");
        let _ = std::fs::remove_dir_all(&store);
    }

    #[test]
    fn revive_reports_success_but_a_failed_worker_with_an_empty_queue_stays_failed() {
        let store = std::env::temp_dir().join(format!("kaos-revive-defect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store);
        std::fs::create_dir_all(&store).unwrap();
        let id = crate::host::found_god(&store, &store, "Tester").unwrap();
        let root = store.join(&id);
        let path = root.join("workspace.json");
        let mut state: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let power = state["agents"][0].clone();
        let mut scribe = power.clone();
        scribe["id"] = 1.into();
        scribe["name"] = "Scribe".into();
        scribe["manager"] = 0.into();
        scribe["status"] = "failed".into();
        scribe["last_prompt"] = "write the report".into();
        scribe["queue"] = serde_json::json!([]);
        state["agents"] = serde_json::json!([power, scribe]);
        // The live case this reproduces — a failed worker with an empty
        // queue and nothing held or paused (#68) — so the only obstacle is
        // the held lock, which the fix must raise in place despite.
        std::fs::write(&path, state.to_string()).unwrap();

        let scribe = Being {
            id: 1,
            name: "Scribe".into(),
            manager: Some(0),
            ..being("failed", false, false)
        };
        let god = God {
            id: id.clone(),
            name: "Tester".into(),
            root: root.clone(),
            cwd: store.clone(),
            universe: "origin".into(),
            beings: vec![scribe],
            links: Vec::new(),
            programs: Vec::new(),
            auto: false,
            held: false,
            open: false,
            updated: 0,
        };
        // Hold the workspace lock the way the live host does. Under the fix,
        // the held lock must not stop the raise: revive applies in place, and
        // only a write the workspace itself refuses falls back to the inbox.
        let _held = crate::workspace::Lock::acquire(&root).unwrap();
        let mut lines = Vec::new();
        let raised = revive_god(&god, Some("1"), &mut lines).unwrap();
        assert_eq!(raised, 1, "revive should claim success: {lines:?}");
        assert!(
            lines.iter().any(|line| line.starts_with("✔")),
            "revive should answer success: {lines:?}"
        );
        // The claim is about the post, not the worker. For it to be true the
        // failed worker's recorded state must actually change.
        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_ne!(
            after["agents"][1]["status"],
            "failed",
            "revive reported {raised} raised ({lines:?}) but the failed worker with an empty \
             queue is still failed: status {} and the unapplied casting sits in {}",
            after["agents"][1]["status"],
            root.join("universe/inbox").display()
        );
        let _ = std::fs::remove_dir_all(&store);
    }
}
