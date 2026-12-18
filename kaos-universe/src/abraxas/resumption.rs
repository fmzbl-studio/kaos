//! Check the lifecycle effects of Abraxas's resume proposals before acceptance.

use crate::cosmos::{Being, Cosmos, God};
use crate::ritual::{Casting, Officiant};
use crate::Rite;
use std::collections::BTreeSet;

pub(super) const GUIDANCE: &str = "RESUMING WORK: (command being message) queues instructions; it does not clear a pause, a hold, or disabled workspace dispatch. When the person asks to resume, start, wake or raise, do it yourself with the Demiurge (below) — `kaos pleroma demiurge revive --all` or `revive ARCHON[/ANGEL]` raises sleeping beings at once, managers first, and starts the Demiurge — rather than proposing (raise being) for the tray. A current explicit resume request authorizes proposing those lifecycle changes despite an older pause; an automatic report alone does not. Keep existing queued work, do not duplicate old charges, and leave unrelated holds intact. A manager with no previous task can be raised to idle so its queued children can run. Say queued until a receipt and fresh worker evidence confirm execution.\n";

/// Whether the person asked for work to run again.
///
/// Any resume verb in the request counts unless the word right before it
/// negates it: "dont que start everything now" was read as a hold, and the
/// plan that answered it raised nothing. Reports are never the person.
fn requested(request: &str) -> bool {
    if request.trim_start().starts_with('[') {
        return false; // [KAOS UPWARD REVIEW] and other host-framed turns.
    }
    let lower = request.to_lowercase();
    // A question about a pause is not a request to end it.
    let asking = [
        "why", "what", "how", "when", "where", "is", "does", "did", "has",
    ];
    if lower.trim_end().ends_with('?')
        && lower
            .split_whitespace()
            .next()
            .is_some_and(|first| asking.contains(&first))
    {
        return false;
    }
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty())
        .collect();
    const VERBS: [&str; 9] = [
        "resume", "unpause", "restart", "wake", "continue", "start", "run", "relaunch", "unblock",
    ];
    const NEGATIONS: [&str; 7] = ["don't", "dont", "not", "never", "no", "stop", "without"];
    words
        .iter()
        .enumerate()
        .any(|(i, word)| VERBS.contains(word) && (i == 0 || !NEGATIONS.contains(&words[i - 1])))
        || lower.contains("keep work alive")
}

fn held(being: &Being) -> bool {
    // Failed includes a turn whose process died mid-run: it starts again
    // only when raised.
    crate::demiurge::sleeping(being)
}

fn target<'a>(cosmos: &'a Cosmos, god: &str, being: &str) -> Option<(&'a God, &'a Being)> {
    let god = cosmos.gods.iter().find(|found| found.id == god)?;
    Some((god, god.being(being)?))
}

pub(super) fn plan(
    source: &str,
    request: &str,
    officiant: &Officiant<'_>,
) -> Result<Casting, String> {
    let casting = crate::ritual::plan_or_enact(source, officiant)?;
    validate(request, &casting, officiant.cosmos)?;
    // Every Abraxas planner passes here. Inside a plane nothing is kept, so
    // nothing made there outlives a watch.
    if crate::plane::current().is_none() {
        super::choice::passing_work_stays_out(request, &casting.rites)?;
    }
    // A resume the person asked for raises and re-attunes beings wherever
    // they are; other rites apply as cast.
    let rites: Vec<Rite> = if requested(request) {
        casting
            .rites
            .iter()
            .filter(|rite| !matches!(rite, Rite::Resume { .. } | Rite::Attune { .. }))
            .cloned()
            .collect()
    } else {
        casting.rites.clone()
    };
    let _ = rites;
    Ok(casting)
}

fn validate(request: &str, casting: &Casting, cosmos: &Cosmos) -> Result<(), String> {
    let resuming = requested(request);
    let raises: BTreeSet<_> = casting
        .rites
        .iter()
        .filter_map(|rite| {
            let Rite::Resume { god, being } = rite else {
                return None;
            };
            let (god, being) = target(cosmos, god, being)?;
            Some((god.id.as_str(), being.id))
        })
        .collect();
    let mut raised = BTreeSet::new();
    for rite in &casting.rites {
        let (god, being, is_raise) = match rite {
            Rite::Resume { god, being } => (god, being, true),
            Rite::Charge { god, being, .. } if resuming => (god, being, false),
            _ => continue,
        };
        let Some((god, being)) = target(cosmos, god, being) else {
            continue;
        };
        // A charge may precede its raise. A raise must follow every paused
        // ancestor's raise, exactly as both runtime owners require.
        let available = if is_raise { &raised } else { &raises };
        let mut next = if is_raise {
            being.manager
        } else {
            Some(being.id)
        };
        let mut visited = BTreeSet::new();
        while let Some(id) = next {
            if !visited.insert(id) {
                return Err(format!(
                    "management cycle in {}; inspect its hierarchy before resuming",
                    god.id
                ));
            }
            let Some(parent) = god.beings.iter().find(|agent| agent.id == id) else {
                return Err(format!(
                    "missing manager {id} in {}; inspect its hierarchy before resuming",
                    god.id
                ));
            };
            if held(parent) && !available.contains(&(god.id.as_str(), id)) {
                return Err(format!(
                    "The resume plan leaves {}/{} ({}) paused or held. A command only queues instructions. Include (raise \"{}/{}\"), with blocking managers raised before their children; keep existing queued work and unrelated holds.",
                    god.id, id, parent.name, god.id, id,
                ));
            }
            next = parent.manager;
        }
        if is_raise {
            raised.insert((god.id.as_str(), being.id));
        } else if !raises.iter().any(|(id, _)| *id == god.id)
            && crate::cosmos::read_projection(&god.root)
                .is_some_and(|state| state["dispatch_enabled"] == false)
        {
            return Err(format!(
                "The resume plan only queues work for {} while workspace dispatch is disabled. Include (raise \"{}/{}\") to enable it, raising blocking managers first.",
                god.name, god.id, being.id,
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{abraxas, universes::Registry};
    use serde_json::json;

    #[test]
    fn resume_requests_are_read_from_the_person_not_their_typos() {
        for asked in [
            "resume the worker",
            "please resume",
            "dont que start everything now",
            "start everything now",
            "Can you restart the Seer?",
            "keep work alive",
        ] {
            assert!(requested(asked), "{asked}");
        }
        for not in [
            "don't start anything",
            "do not resume it",
            "why is it paused?",
            "why won't the worker resume?",
            "[KAOS UPWARD REVIEW] resume mentioned in report",
        ] {
            assert!(!requested(not), "{not}");
        }
    }

    #[test]
    fn a_resume_request_repairs_charge_only_and_child_first_plans_before_acceptance() {
        let root = std::env::temp_dir().join(format!(
            "kaos-resume-plan-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let store = root.join("god");
        let workspace = store.join("a1b2");
        std::fs::create_dir_all(&workspace).unwrap();
        let state = json!({"dispatch_enabled":false,"agents":[
            {"id":0,"name":"Manager","role":"manager","manager":null,"paused":true,"held":false,"status":"paused","queue":[]},
            {"id":1,"name":"Worker","role":"worker","manager":0,"paused":false,"held":true,"status":"stopped","queue":[]},
            {"id":2,"name":"Unrelated","role":"worker","manager":0,"paused":true,"status":"paused","queue":[]}
        ]});
        crate::atomic_write(&workspace.join("workspace.json"), &state.to_string()).unwrap();
        let registry = Registry::open_in(&store.join(".universe")).unwrap();
        let universe = registry.active();
        let cosmos = Cosmos::read_in(&store, &registry);
        let charge = "(command \"a1b2/Worker\" \"Continue the accepted work\")";
        let fixed = format!("({charge} (raise \"a1b2/0\") (raise \"a1b2/1\"))");
        let attempts = std::cell::Cell::new(0);
        let mut chat = abraxas::Chat::open_in(&root.join("sessions"), "resume-test");
        let vision = abraxas::converse(
            &mut chat,
            "resume the worker",
            &registry,
            &cosmos,
            &universe,
            "a1b2",
            &|_, prompt| {
                let n = attempts.get();
                attempts.set(n + 1);
                if n > 0 {
                    assert!(prompt.live.contains("paused or held"));
                }
                Ok(format!(
                    "Ready for acceptance.\n```rebis\n{}\n```",
                    match n {
                        0 => charge.to_string(),
                        1 => format!("({charge} (raise \"a1b2/1\") (raise \"a1b2/0\"))"),
                        2 => fixed.clone(),
                        _ => panic!("the corrected plan must pass"),
                    }
                ))
            },
        )
        .unwrap();
        assert_eq!(attempts.get(), 3);
        assert_eq!(vision.retries.len(), 2);
        assert_eq!(vision.casting.as_ref().unwrap().rites.len(), 3);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(
                &std::fs::read_to_string(workspace.join("workspace.json")).unwrap()
            )
            .unwrap(),
            state,
            "planning never resumes anything before acceptance"
        );
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe,
            god: "a1b2".into(),
            by: "test".into(),
        };
        // Explicitly queuing work for later must still leave a pause intact.
        assert!(plan(charge, "queue instructions for later", &officiant).is_ok());
        assert!(plan(charge, "why won't the worker resume?", &officiant).is_ok());
        assert!(plan(
            charge,
            "[KAOS UPWARD REVIEW] resume mentioned in report",
            &officiant
        )
        .is_ok());
        assert!(!vision
            .casting
            .unwrap()
            .rites
            .iter()
            .any(|rite| matches!(rite, Rite::Resume { being, .. } if being == "2")));
        // Dispatch can be disabled independently of individual pause flags.
        let mut unheld = Cosmos::read_in(&store, &registry);
        for being in &mut std::sync::Arc::make_mut(&mut unheld.gods[0]).beings {
            being.paused = false;
            being.held = false;
            being.status = "idle".into();
        }
        let blocked = crate::ritual::plan_or_enact(charge, &officiant).unwrap();
        assert!(validate("resume the worker", &blocked, &unheld)
            .unwrap_err()
            .contains("dispatch is disabled"));
        let shown = abraxas::state(&registry, &cosmos, &officiant.universe, "a1b2");
        assert!(shown.contains("dispatch disabled"));
        assert!(shown.contains("paused=true"));
        assert!(shown.contains("held=true"));
        assert!(shown.contains("manager=0"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
