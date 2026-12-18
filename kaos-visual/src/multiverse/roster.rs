//! Bounded, read-only views of the same households shown on Home.
use super::*;

fn usage(u: kaos_core::tokens::Usage) -> Value {
    json!({
        "calls": u.calls, "input": u.prompt, "output": u.output, "total": u.total(),
        "fresh": u.prompt.saturating_sub(u.cached), "cached": u.cached,
        "cache_written": u.written, "cache_hit_rate": u.cache_hit_rate()
    })
}

impl Studio {
    fn roster_ready(&self) -> bool {
        self.grove_open == self.open.id && !self.grove_open.is_empty()
    }

    pub(super) fn roster_summary(&self) -> Value {
        if !self.roster_ready() {
            return json!({"ready":false});
        }
        let t = &self.tally;
        json!({
            "ready":true, "gods":t.residents.len(), "agents":t.beings,
            "working":t.working, "failed":t.failed, "held":t.held, "queued_messages":t.queued,
            "usage":usage(t.spend)
        })
    }

    pub(crate) fn roster_page(&mut self, request: &Value) -> Result<Value, String> {
        // Poll the background reader without waiting for an in-flight refresh.
        self.sync(false);
        if !self.roster_ready() {
            return Ok(json!({"ready":false, "multiverse":self.open.id}));
        }
        let status = request
            .get("status")
            .map_or(Some("all"), Value::as_str)
            .ok_or("status must be text")?;
        if !matches!(
            status,
            "all" | "failed" | "working" | "held" | "queued" | "waiting"
        ) {
            return Err("unknown agent status filter".into());
        }
        let owner = request
            .get("god")
            .map_or(Some(""), Value::as_str)
            .ok_or("god must be an id")?;
        let number = |key: &str, default: usize| -> Result<usize, String> {
            request.get(key).map_or(Ok(default), |v| {
                v.as_u64()
                    .and_then(|n| n.try_into().ok())
                    .ok_or_else(|| format!("{key} must be a nonnegative integer"))
            })
        };
        let offset = number("offset", 0)?;
        let limit = number("limit", 12)?;
        if !(1..=32).contains(&limit) {
            return Err("limit must be between 1 and 32".into());
        }
        let mut rows = Vec::with_capacity(limit);
        let mut matches = 0;
        let mut next = None;
        'gods: for god in &self.tally.residents {
            if !owner.is_empty() && god.id != owner {
                continue;
            }
            for agent in &god.beings {
                let include = match status {
                    "failed" => agent.status == "failed",
                    "working" => agent.working(),
                    "held" => agent.paused || agent.held,
                    "queued" => agent.queued > 0,
                    "waiting" => chain::Status::of(agent) == chain::Status::Waiting,
                    _ => true,
                };
                if !include {
                    continue;
                }
                if matches < offset {
                    matches += 1;
                    continue;
                }
                if rows.len() == limit {
                    next = Some(matches);
                    break 'gods;
                }
                matches += 1;
                rows.push(json!({
                    "god":god.id, "agent":agent.id, "name":agent.name.chars().take(80).collect::<String>(),
                    "status":agent.status, "paused":agent.paused, "held":agent.held,
                    "queued":agent.queued, "calls":agent.tokens.calls,"tokens":agent.tokens.total(),
                    "usage":usage(agent.tokens),
                    "spot":format!("{}/{}/{}/{}",self.open.id,god.universe,god.id,agent.id)
                }));
            }
        }
        Ok(json!({"ready":true,"multiverse":self.open.id,"agents":rows,"next_offset":next}))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{scratch, write_god};
    use super::*;

    #[test]
    fn roster_and_home_share_scope_even_when_both_origins_have_agents() {
        let store = scratch("roster-scope");
        let mut catalog =
            kaos_universe::Catalog::open_in(&kaos_universe::universe_dir_in(&store)).unwrap();
        let here = catalog.open_one();
        let away = catalog.create("Separate").unwrap();
        for (mv, id, count) in [(&here, "aaaa", 11), (&away, "bbbb", 80)] {
            write_god(&store, id, id);
            let path = store.join(id).join("workspace.json");
            let mut state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let a = &mut state["agents"][1];
            a["tokens"] = json!({"in":count,"out":3,"cached":5,"written":2,"calls":1});
            a["status"] = json!("failed");
            a["queue"] = json!(["private work"]);
            std::fs::write(&path, state.to_string()).unwrap();
            mv.registry()
                .unwrap()
                .resolve("origin")
                .unwrap()
                .admit(id)
                .unwrap();
        }
        catalog.enter(&here).unwrap();
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);
        assert_eq!(studio.world.gods.len(), 2);
        let summary = studio.roster_summary();
        assert_eq!(summary["agents"], 2, "{summary}");
        assert_eq!(summary["failed"], 1);
        assert_eq!(summary["queued_messages"], 1);
        assert_eq!(summary["usage"]["input"], 11);
        assert_eq!(summary["usage"]["cached"], 5);
        assert_eq!(summary["usage"]["cache_written"], 2);
        assert_eq!(summary["usage"]["fresh"], 6);
        assert_eq!(summary["usage"]["total"], 14);
        assert_eq!(summary["usage"]["cache_hit_rate"], 5.0 / 11.0);
        assert!(usage(Default::default())["cache_hit_rate"].is_null());
        let first = studio.roster_page(&json!({"limit":1})).unwrap();
        assert_eq!(first["next_offset"], 1);
        assert_eq!(
            first["agents"][0]["usage"]["total"],
            first["agents"][0]["tokens"]
        );
        let last = studio.roster_page(&json!({"limit":1,"offset":1})).unwrap();
        assert_eq!(last["agents"][0]["agent"], 1);
        assert!(last["next_offset"].is_null());
        let failed = studio.roster_page(&json!({"status":"failed"})).unwrap();
        assert_eq!(failed["agents"], last["agents"]);
        assert!(!failed.to_string().contains("private work"));
        assert_eq!(
            studio.tally.first_failed.as_ref().unwrap().0,
            Key::Being("aaaa".into(), 1)
        );
        assert!(studio.roster_page(&json!({"limit":33})).is_err());
        assert!(studio.roster_page(&json!({"status":"typo"})).is_err());
        studio.enter(&away);
        studio.sync(true);
        assert_eq!(studio.roster_summary()["usage"]["input"], 80);
        assert_eq!(
            studio.roster_page(&json!({"god":"aaaa"})).unwrap()["agents"],
            json!([])
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
