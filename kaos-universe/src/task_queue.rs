//! A one-turn snapshot of queued tasks, shared by windows and background hosts.
use serde_json::Value;

/// Select beings by id or exact name. An empty list means the whole God.
/// Validate the complete request before changing any queue.
pub fn plan(
    state: &Value,
    beings: &[String],
    count: Option<usize>,
) -> Result<Vec<(u64, usize)>, String> {
    if count == Some(0) {
        return Err("queue batch size must be greater than zero".into());
    }
    let agents = state["agents"]
        .as_array()
        .ok_or("workspace has no agents")?;
    let mut selected = std::collections::BTreeSet::new();
    for name in beings {
        let by_id = name
            .parse::<u64>()
            .ok()
            .and_then(|id| agents.iter().find(|agent| agent["id"].as_u64() == Some(id)));
        let found = if let Some(agent) = by_id {
            agent
        } else {
            let matches: Vec<_> = agents
                .iter()
                .filter(|agent| {
                    agent["name"]
                        .as_str()
                        .is_some_and(|value| value.eq_ignore_ascii_case(name))
                })
                .collect();
            match matches.as_slice() {
                [agent] => *agent,
                [] => return Err(format!("no agent {name:?}")),
                _ => return Err(format!("agent name {name:?} is ambiguous; use its id")),
            }
        };
        selected.insert(found["id"].as_u64().ok_or("agent has no id")?);
    }
    agents
        .iter()
        .filter(|agent| {
            beings.is_empty()
                || agent["id"]
                    .as_u64()
                    .is_some_and(|id| selected.contains(&id))
        })
        .map(|agent| {
            let id = agent["id"].as_u64().ok_or("agent has no id")?;
            let queue = agent["queue"].as_array().ok_or("agent has no queue")?;
            if queue.iter().any(|message| !message.is_string()) {
                return Err(format!("agent {id} has an invalid queued item"));
            }
            Ok((id, count.unwrap_or(queue.len()).min(queue.len())))
        })
        .filter(|result| !matches!(result, Ok((_, 0))))
        .collect()
}

/// How much of a being's queue an operation leaves in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Everything currently queued.
    All,
    /// Only the first `count` items, in queue order.
    First(usize),
    /// Everything after the first `count` items, in queue order.
    Rest(usize),
    /// Nothing.
    None,
}

/// Select beings by id or exact name and say how many items each keeps.
/// An empty list means the whole God. Validate the complete request before
/// changing any queue.
pub fn keep(state: &Value, beings: &[String], keep: Keep) -> Result<Vec<(u64, usize)>, String> {
    if let Keep::First(0) = keep {
        return Err("queue batch size must be greater than zero".into());
    }
    let agents = state["agents"]
        .as_array()
        .ok_or("workspace has no agents")?;
    let mut selected = std::collections::BTreeSet::new();
    for name in beings {
        let by_id = name
            .parse::<u64>()
            .ok()
            .and_then(|id| agents.iter().find(|agent| agent["id"].as_u64() == Some(id)));
        let found = if let Some(agent) = by_id {
            agent
        } else {
            let matches: Vec<_> = agents
                .iter()
                .filter(|agent| {
                    agent["name"]
                        .as_str()
                        .is_some_and(|value| value.eq_ignore_ascii_case(name))
                })
                .collect();
            match matches.as_slice() {
                [agent] => *agent,
                [] => return Err(format!("no agent {name:?}")),
                _ => return Err(format!("agent name {name:?} is ambiguous; use its id")),
            }
        };
        selected.insert(found["id"].as_u64().ok_or("agent has no id")?);
    }
    agents
        .iter()
        .filter(|agent| {
            beings.is_empty()
                || agent["id"]
                    .as_u64()
                    .is_some_and(|id| selected.contains(&id))
        })
        .map(|agent| {
            let id = agent["id"].as_u64().ok_or("agent has no id")?;
            let queue = agent["queue"].as_array().ok_or("agent has no queue")?;
            if queue.iter().any(|message| !message.is_string()) {
                return Err(format!("agent {id} has an invalid queued item"));
            }
            let kept = match keep {
                Keep::All => queue.len(),
                Keep::First(n) => n.min(queue.len()),
                Keep::Rest(n) => queue.len().saturating_sub(n),
                Keep::None => 0,
            };
            Ok((id, kept))
        })
        .collect()
}

/// Replace a being's whole queue with `items`, in the given order.
/// An empty `beings` list means the whole God. Validate the complete request
/// before changing any queue.
pub fn remake(state: &Value, beings: &[String], _items: &[String]) -> Result<Vec<u64>, String> {
    let agents = state["agents"]
        .as_array()
        .ok_or("workspace has no agents")?;
    let mut selected = std::collections::BTreeSet::new();
    for name in beings {
        let by_id = name
            .parse::<u64>()
            .ok()
            .and_then(|id| agents.iter().find(|agent| agent["id"].as_u64() == Some(id)));
        let found = if let Some(agent) = by_id {
            agent
        } else {
            let matches: Vec<_> = agents
                .iter()
                .filter(|agent| {
                    agent["name"]
                        .as_str()
                        .is_some_and(|value| value.eq_ignore_ascii_case(name))
                })
                .collect();
            match matches.as_slice() {
                [agent] => *agent,
                [] => return Err(format!("no agent {name:?}")),
                _ => return Err(format!("agent name {name:?} is ambiguous; use its id")),
            }
        };
        selected.insert(found["id"].as_u64().ok_or("agent has no id")?);
    }
    Ok(agents
        .iter()
        .filter(|agent| {
            beings.is_empty()
                || agent["id"]
                    .as_u64()
                    .is_some_and(|id| selected.contains(&id))
        })
        .map(|agent| agent["id"].as_u64().ok_or("agent has no id"))
        .collect::<Result<Vec<_>, _>>()?)
}

/// Only the snapshotted prefix joins the next turn; later arrivals wait.
pub fn batch_size(queued: usize, batch: usize, legacy_all: bool) -> usize {
    if legacy_all {
        queued
    } else {
        batch.max(1).min(queued)
    }
}

pub fn saved_batch(agent: &Value) -> usize {
    batch_size(
        agent["queue"].as_array().map_or(0, Vec::len),
        agent["queue_batch"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0),
        agent["batch_next_turn"] == true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn whole_god_selected_agents_and_bounded_batches_keep_fifo() {
        let state = json!({"agents":[
            {"id":0,"name":"God","queue":["first","second"]},
            {"id":1,"name":"Worker","queue":["a","b","c"]},
            {"id":2,"name":"Idle","queue":[]}
        ]});
        assert_eq!(plan(&state, &[], None).unwrap(), vec![(0, 2), (1, 3)]);
        assert_eq!(
            plan(&state, &["worker".into(), "1".into()], Some(2)).unwrap(),
            vec![(1, 2)]
        );
        assert_eq!(plan(&state, &[], Some(1)).unwrap(), vec![(0, 1), (1, 1)]);
        assert!(plan(&state, &["0".into(), "missing".into()], None).is_err());
        assert!(plan(&state, &[], Some(0)).is_err());
    }

    #[test]
    fn keep_first_rest_and_none_count_what_survives() {
        let state = json!({"agents":[
            {"id":0,"name":"God","queue":["first","second","third"]},
            {"id":1,"name":"Worker","queue":["a","b","c","d"]}
        ]});
        assert_eq!(keep(&state, &[], Keep::All).unwrap(), vec![(0, 3), (1, 4)]);
        assert_eq!(
            keep(&state, &["Worker".into()], Keep::First(2)).unwrap(),
            vec![(1, 2)]
        );
        assert_eq!(
            keep(&state, &["Worker".into()], Keep::Rest(3)).unwrap(),
            vec![(1, 1)]
        );
        assert_eq!(
            keep(&state, &["Worker".into()], Keep::Rest(10)).unwrap(),
            vec![(1, 0)]
        );
        assert_eq!(
            keep(&state, &["Worker".into()], Keep::None).unwrap(),
            vec![(1, 0)]
        );
        assert!(keep(&state, &["Worker".into()], Keep::First(0)).is_err());
        assert!(keep(&state, &["missing".into()], Keep::None).is_err());
    }

    #[test]
    fn remake_selects_beings_and_reports_ids() {
        let state = json!({"agents":[
            {"id":0,"name":"God","queue":["first"]},
            {"id":1,"name":"Worker","queue":["a"]},
            {"id":2,"name":"Idle","queue":[]}
        ]});
        assert_eq!(remake(&state, &[], &[]).unwrap(), vec![0, 1, 2]);
        assert_eq!(
            remake(&state, &["worker".into(), "0".into()], &["x".to_string()]).unwrap(),
            vec![0, 1]
        );
        assert!(remake(&state, &["missing".into()], &[]).is_err());
    }
}
