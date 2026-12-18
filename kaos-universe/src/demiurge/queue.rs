use super::*;

struct Push {
    god: Option<String>,
    beings: Vec<String>,
    count: Option<usize>,
}

fn parse(words: &[String], all: bool) -> Result<Push, String> {
    let mut request = Push {
        god: None,
        beings: Vec::new(),
        count: None,
    };
    let mut args = words.iter();
    let mut mode = false;
    while let Some(word) = args.next() {
        match word.as_str() {
            "--next" | "--count" => {
                if mode {
                    return Err("choose either --next or --count N".into());
                }
                mode = true;
                request.count = Some(if word == "--next" {
                    1
                } else {
                    args.next()
                        .and_then(|n| n.parse::<usize>().ok())
                        .filter(|n| *n > 0)
                        .ok_or("--count requires a positive integer")?
                });
            }
            "--agent" => request.beings.push(
                args.next()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("--agent requires an id or name")?
                    .clone(),
            ),
            value if value.starts_with('-') => {
                return Err(format!("unknown push option {value:?}"))
            }
            value if request.god.is_none() => {
                if let Some((god, being)) = value.split_once('/') {
                    if god.trim().is_empty() || being.trim().is_empty() {
                        return Err("name a God or God/agent".into());
                    }
                    request.god = Some(god.into());
                    request.beings.push(being.into());
                } else {
                    request.god = Some(value.into());
                }
            }
            _ => return Err("quote the God name; select more agents with --agent NAME".into()),
        }
    }
    if request.god.is_none() && (!all || !request.beings.is_empty()) {
        return Err(format!(
            "name a God or God/agent, or use --all for every God\n{USAGE}"
        ));
    }
    Ok(request)
}

pub(super) fn push(
    catalog: &mut Catalog,
    mv: &Multiverse,
    words: &[String],
    all: bool,
) -> Result<String, String> {
    let request = parse(words, all)?;
    let gods = gods_of(catalog, mv)?;
    let chosen: Vec<_> = if let Some(name) = &request.god {
        let matches: Vec<_> = gods
            .iter()
            .filter(|god| god.id == *name || god.name.eq_ignore_ascii_case(name))
            .collect();
        match matches.as_slice() {
            [god] => vec![*god],
            [] => return Err(format!("no God {name:?} in {}", mv.name)),
            _ => return Err(format!("God name {name:?} is ambiguous; use its id")),
        }
    } else {
        gods.iter().collect()
    };
    let mut lines = Vec::new();
    let mut prepared = false;
    let mut accepted = 0;
    for god in chosen {
        match push_god(god, &request.beings, request.count) {
            Ok((answer, work)) => {
                accepted += 1;
                prepared |= work;
                lines.push(format!("{}: {answer}", god.name));
            }
            Err(error) => lines.push(format!("{}: failed: {error}", god.name)),
        }
    }
    if accepted == 0 && !lines.is_empty() {
        return Err(lines.join("\n"));
    }
    if prepared {
        if catalog.is_paused(mv) {
            lines.push(format!(
                "{} is paused; use demiurge raise to dispatch when ready",
                mv.name
            ));
        } else {
            lines.push(match raise(catalog, mv) {
                Ok(answer) => answer,
                Err(error) => {
                    format!("Batches prepared, but the Demiurge could not start: {error}")
                }
            });
        }
    }
    if lines.is_empty() {
        lines.push("No Gods in this Pleroma.".into());
    }
    Ok(lines.join("\n"))
}

fn push_god(god: &God, beings: &[String], count: Option<usize>) -> Result<(String, bool), String> {
    // Resolve every selected being before posting anything to an owner.
    let state: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(god.root.join("workspace.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if crate::task_queue::plan(&state, beings, count)?.is_empty() {
        return Ok(("no queued tasks in the selected agents".into(), false));
    }
    if let Ok(_lock) = crate::workspace::Lock::acquire(&god.root) {
        return crate::workspace::push_queue(&god.root, beings, count).map(|answer| (answer, true));
    }
    let rite = Rite::PushQueue {
        god: god.id.clone(),
        beings: beings.to_vec(),
        count,
    };
    crate::delivery::post(&god.root.join("universe/inbox"), &[rite])?;
    Ok((
        "queue push sent to its owner; applies between turns. Tasks have not started yet".into(),
        true,
    ))
}

struct Drain {
    god: String,
    beings: Vec<String>,
    needle: Option<String>,
    keep: usize,
}

fn parse_drain(words: &[String]) -> Result<Drain, String> {
    let mut god = None;
    let mut beings = Vec::new();
    let mut needle = None;
    let mut keep = 0;
    let mut args = words.iter();
    while let Some(word) = args.next() {
        match word.as_str() {
            "--match" => {
                needle = Some(
                    args.next()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or("--match requires the text the retired items contain")?
                        .clone(),
                );
            }
            "--keep" => {
                keep = args
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .ok_or("--keep requires a count")?;
            }
            "--agent" => beings.push(
                args.next()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("--agent requires an id or name")?
                    .clone(),
            ),
            value if value.starts_with('-') => {
                return Err(format!("unknown drain option {value:?}"))
            }
            value if god.is_none() => match value.split_once('/') {
                Some((name, being)) if !name.trim().is_empty() && !being.trim().is_empty() => {
                    god = Some(name.to_string());
                    beings.push(being.to_string());
                }
                Some(_) => return Err("name a God/agent".into()),
                None => god = Some(value.to_string()),
            },
            _ => return Err("quote the God name; select more agents with --agent NAME".into()),
        }
    }
    let god = god.ok_or_else(|| format!("name a God/agent to drain\n{USAGE}"))?;
    if beings.is_empty() {
        return Err(
            "name the agents to drain (GOD/AGENT or --agent); a whole God is never drained blind"
                .into(),
        );
    }
    Ok(Drain {
        god,
        beings,
        needle,
        keep,
    })
}

/// Retire queued items of the named agents now, or between turns when the
/// host is running one of that God's beings.
pub(super) fn drain(
    catalog: &Catalog,
    mv: &Multiverse,
    words: &[String],
) -> Result<String, String> {
    let request = parse_drain(words)?;
    let gods = gods_of(catalog, mv)?;
    let matches: Vec<_> = gods
        .iter()
        .filter(|god| god.id == request.god || god.name.eq_ignore_ascii_case(&request.god))
        .collect();
    let god = match matches.as_slice() {
        [god] => *god,
        [] => return Err(format!("no God {:?} in {}", request.god, mv.name)),
        _ => {
            return Err(format!(
                "God name {:?} is ambiguous; use its id",
                request.god
            ))
        }
    };
    if let Ok(_lock) = crate::workspace::Lock::acquire(&god.root) {
        return crate::workspace::retire_queue(
            &god.root,
            &request.beings,
            request.needle.as_deref(),
            request.keep,
        )
        .map(|answer| format!("{}: {answer}", god.name));
    }
    let rite = Rite::RetireQueue {
        god: god.id.clone(),
        beings: request.beings,
        needle: request.needle,
        keep: request.keep,
    };
    crate::delivery::post(&god.root.join("universe/inbox"), &[rite])?;
    host::wake(&crate::god_store());
    Ok(format!(
        "{}: a turn is running there; the drain applies before its next turn",
        god.name
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn push_modes_and_agent_selection_are_unambiguous() {
        let all = parse(&args(&["Ledger"]), false).unwrap();
        assert!(all.count.is_none() && all.beings.is_empty());
        let next = parse(&args(&["Ledger/0", "--next"]), false).unwrap();
        assert_eq!(next.count, Some(1));
        assert_eq!(next.beings, vec!["0"]);
        let selected = parse(
            &args(&[
                "Ledger", "--agent", "1", "--agent", "Scribe", "--count", "3",
            ]),
            false,
        )
        .unwrap();
        assert_eq!(selected.beings, vec!["1", "Scribe"]);
        assert_eq!(selected.count, Some(3));
        for words in [
            &["Ledger", "--count", "0"][..],
            &["Ledger", "--next", "--count", "2"],
            &["Ledger", "--agent"],
            &["Ledger/"],
        ] {
            assert!(parse(&args(words), false).is_err());
        }
        assert!(parse(&[], false).is_err());
        assert!(parse(&[], true).is_ok());
    }

    #[test]
    fn a_drain_names_its_agents_and_never_a_whole_god() {
        let one = parse_drain(&args(&[
            "Pm Lab", "--agent", "0", "--match", "cycle-9", "--keep", "2",
        ]))
        .unwrap();
        assert_eq!(
            (one.god.as_str(), one.beings.clone()),
            ("Pm Lab", vec!["0".to_string()])
        );
        assert_eq!((one.needle.as_deref(), one.keep), (Some("cycle-9"), 2));
        let slash = parse_drain(&args(&["Pm Lab/Pm Lab Manager"])).unwrap();
        assert_eq!(slash.beings, vec!["Pm Lab Manager"]);
        assert!(slash.needle.is_none());
        for words in [
            &["Pm Lab"][..],
            &[],
            &["Pm Lab/0", "--match"],
            &["Pm Lab/0", "--keep", "x"],
        ] {
            assert!(parse_drain(&args(words)).is_err(), "{words:?}");
        }
    }
}
