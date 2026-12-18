//! Any being, printed back as the Rebis that would create it.
//!
//! This is what makes "a God is a Rebis program" a fact rather than a slogan.
//! Click a worker and you get the rite that summoned it; click its God and you
//! get its whole household, in order, with its bindings and vigils; click the
//! universe and you get its laws, its bonds and its Gods.
//!
//! An incarnation is not a description — it is castable. Because every rite
//! converges on a name, casting a being's incarnation into an empty God builds
//! that being, and casting it where the being already exists refreshes its
//! charge and changes nothing else. So the same text is the inspector, the
//! export format, and the migration.

use crate::cosmos::{Being, Cosmos, God};
use crate::law;
use crate::library;
use crate::universes::{Registry, Universe};

/// Quote a string the way Rebis reads one back.
#[must_use]
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => {}
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// One being: the rite that makes it, plus its vigil and its links.
#[must_use]
pub fn being(god: &God, being: &Being) -> String {
    let mut source = format!(
        "; {} — {} of Archon {} ({})\n; {} · model {} · {}\n; Cast this anywhere to make the same Angel; it converges on the name.\n(\n  (# pleroma/core)\n",
        being.name,
        being.role,
        god.name,
        god.id,
        being.status,
        if being.model.is_empty() { "inherited" } else { &being.model },
        match being.manager.and_then(|id| god.beings.iter().find(|other| other.id == id)) {
            Some(manager) => format!("reports to {}", manager.name),
            None => "answers to the user".into(),
        }
    );
    source.push_str(&format!("  {}\n", invocation(god, being)));
    if let Some(vigil) = &being.vigil {
        source.push_str(&format!(
            "  (set-watch {} {} {})\n",
            quote(&being.name),
            quote(&vigil.every.to_string()),
            quote(&vigil.charge)
        ));
    }
    for (a, b) in links_of(god, being.id) {
        source.push_str(&format!("  (yoke {} {})\n", quote(&a), quote(&b)));
    }
    source.push(')');
    source
}

fn invocation(god: &God, being: &Being) -> String {
    if being.id == 0 {
        return format!("(enthrone {} {})", quote(&god.name), quote(&being.task));
    }
    let lord = being
        .manager
        .filter(|id| *id != 0)
        .and_then(|id| god.beings.iter().find(|other| other.id == id))
        .map(|manager| manager.name.clone())
        .unwrap_or_default();
    format!(
        "(incarnate {} {} {} {} {})",
        quote(&being.name),
        quote(&being.role),
        quote(&lord),
        quote(&being.model),
        quote(&being.task)
    )
}

fn links_of(god: &God, id: u64) -> Vec<(String, String)> {
    let name_of = |id: u64| {
        god.beings
            .iter()
            .find(|being| being.id == id)
            .map(|being| being.name.clone())
    };
    god.links
        .iter()
        .filter(|(a, b)| *a == id || *b == id)
        .filter_map(|(a, b)| Some((name_of(*a)?, name_of(*b)?)))
        .collect()
}

/// A whole God: every being it has, in management order, then its links and
/// its vigils. Managers come before the beings that report to them, so the
/// source can be cast top to bottom.
#[must_use]
pub fn god(god: &God) -> String {
    let top = god.beings.iter().find(|being| being.id == 0);
    let mut source = format!(
        "; {} ({}) — an Archon, as the mystery that would make it\n; {} angel(s) · {} working · {} · {}\n; Directory {}\n(\n  (# pleroma/core)\n",
        god.name,
        god.id,
        god.beings.len(),
        god.active(),
        if god.auto { "Auto" } else { "reviewed" },
        if god.open { "open in a window" } else { "closed" },
        god.cwd.display()
    );
    if let Some(top) = top {
        source.push_str(&format!(
            "  ; the Archon itself\n  (enthrone {} {})\n",
            quote(&god.name),
            quote(&top.task)
        ));
    }
    let mut ordered: Vec<&Being> = god.beings.iter().filter(|being| being.id != 0).collect();
    ordered.sort_by_key(|being| (depth(god, being), being.id));
    for being in &ordered {
        source.push_str(&format!("  {}\n", invocation(god, being)));
    }
    for being in god.beings.iter().filter(|being| being.vigil.is_some()) {
        let vigil = being.vigil.as_ref().expect("filtered above");
        source.push_str(&format!(
            "  (set-watch {} {} {})\n",
            quote(&being.name),
            quote(&vigil.every.to_string()),
            quote(&vigil.charge)
        ));
    }
    let mut links: Vec<(String, String)> = god
        .links
        .iter()
        .filter_map(|(a, b)| {
            let name = |id: u64| {
                god.beings
                    .iter()
                    .find(|being| being.id == id)
                    .map(|being| being.name.clone())
            };
            Some((name(*a)?, name(*b)?))
        })
        .collect();
    links.dedup();
    for (a, b) in links {
        source.push_str(&format!("  (yoke {} {})\n", quote(&a), quote(&b)));
    }
    if !god.programs.is_empty() {
        source.push_str(&format!(
            "  ; {} program(s) live in this God: {}\n",
            god.programs.len(),
            god.programs.join(", ")
        ));
    }
    source.push(')');
    source
}

fn depth(god: &God, being: &Being) -> usize {
    let mut depth = 0;
    let mut current = being;
    while let Some(manager) = current
        .manager
        .and_then(|id| god.beings.iter().find(|other| other.id == id))
    {
        depth += 1;
        if depth > 16 {
            break;
        }
        current = manager;
    }
    depth
}

/// A whole universe: its laws, its bonds, its Gods, its genesis. Casting this
/// into an empty multiverse rebuilds the shape of this one.
#[must_use]
pub fn universe(registry: &Registry, universe: &Universe, cosmos: &Cosmos) -> String {
    let gods = cosmos.in_universe(universe);
    let mut source = format!(
        "; {} ({}) — an Aeon, as the mystery that would make it\n; {} archon(s) · {} angel(s) · {} fate(s) · {} fact(s)\n(\n  (# pleroma/aeons)\n  (# pleroma/fate)\n  (aeon {})\n",
        universe.name,
        universe.id,
        gods.len(),
        gods.iter().map(|god| god.beings.len()).sum::<usize>(),
        law::read(universe).len(),
        crate::chronicle::Chronicle::open(universe).len(),
        quote(&universe.name)
    );
    for law in law::read(universe) {
        source.push_str(&format!(
            "  (in-aeon {} {} {})\n",
            quote(&universe.id),
            quote(&law.name),
            quote(&law.text)
        ));
    }
    for (to, flows) in registry.bonds_from(&universe.id) {
        let flows: Vec<&str> = flows.iter().map(|flow| flow.label()).collect();
        source.push_str(&format!(
            "  (syzygy {} {} {})\n",
            quote(&universe.id),
            quote(&to),
            quote(&flows.join(","))
        ));
    }
    for god in &gods {
        let objective = god
            .beings
            .iter()
            .find(|being| being.id == 0)
            .map(|being| being.task.clone())
            .unwrap_or_default();
        source.push_str(&format!(
            "  (enthrone-in {} {} {})\n",
            quote(&universe.id),
            quote(&god.name),
            quote(&objective)
        ));
        // The household. Beings are addressed "god/being" of a God the same
        // program is founding, which is how the planner writes down who the
        // founding is about to make; every line is the full `incarnate`
        // form, so the model and the task travel with the being.
        let mut ordered: Vec<&Being> = god.beings.iter().filter(|being| being.id != 0).collect();
        ordered.sort_by_key(|being| being.id);
        for being in &ordered {
            let lord = if let Some(manager) = being.manager {
                god.beings
                    .iter()
                    .find(|other| other.id == manager)
                    .map(|other| other.name.clone())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            source.push_str(&format!(
                "  (in-archon {} (incarnate {} {} {} {} {}))\n",
                quote(&god.name),
                quote(&being.name),
                quote(&being.role),
                quote(&lord),
                quote(&being.model),
                quote(&being.task),
            ));
        }
        // What the household carries between its beings: the vigils that
        // make some of them permanent, and the links that let them speak.
        for being in god.beings.iter().filter(|being| being.vigil.is_some()) {
            let vigil = being.vigil.as_ref().expect("filtered above");
            source.push_str(&format!(
                "  (in-archon {} (set-watch {} {} {}))\n",
                quote(&god.name),
                quote(&being.name),
                quote(&vigil.every.to_string()),
                quote(&vigil.charge),
            ));
        }
        let mut links: Vec<(String, String)> = god
            .links
            .iter()
            .filter_map(|(a, b)| {
                let name = |id: u64| {
                    god.beings
                        .iter()
                        .find(|being| being.id == id)
                        .map(|being| being.name.clone())
                };
                Some((name(*a)?, name(*b)?))
            })
            .collect();
        links.dedup();
        for (a, b) in links {
            source.push_str(&format!(
                "  (in-archon {} (yoke {} {}))\n",
                quote(&god.name),
                quote(&a),
                quote(&b),
            ));
        }
    }
    if let Some(genesis) = library::genesis(universe) {
        source.push_str("  ; its genesis — the rules by which it grows its own Gods:\n");
        for line in genesis.lines() {
            source.push_str(&format!("  ; {line}\n"));
        }
    }
    source.push(')');
    source
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ritual::{plan, Officiant};
    use serde_json::json;

    #[test]
    fn an_incarnation_is_castable_rebis_that_rebuilds_what_it_describes() {
        let root = std::env::temp_dir().join(format!("kaos-incarnation-{}", crate::stamp()));
        let store = root.join("store");
        let god_root = store.join("abcd");
        std::fs::create_dir_all(&god_root).unwrap();
        std::fs::write(
            god_root.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":[
                {"id":0,"name":"Ledger","role":"manager","manager":null,"status":"idle","task":"Keep billing honest","queue":[]},
                {"id":1,"name":"Maker","role":"worker","manager":0,"status":"done","task":"Write the fix","queue":[],
                 "session":{"model":"claude"}},
                {"id":2,"name":"Critic","role":"worker","manager":0,"status":"idle","task":"Break it","queue":[],
                 "vigil":{"every":900,"charge":"Check the billing tests","last":0}}],
                "network":{"links":[[1,2]]},
                "programs":[{"id":1,"revisions":[{"title":"Nightly","source":"(+ 1 2)","explanation":""}],"runs":[]}]})
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            god_root.join("meta.json"),
            json!({"name":"Ledger"}).to_string(),
        )
        .unwrap();

        let mut registry = Registry::open_in(&root.join(".universe")).unwrap();
        let home = registry.create("books", "Books").unwrap();
        registry.place("abcd", &home).unwrap();
        law::decree(&home, &crate::Law::new("tested", "Ship tests.", &home.id)).unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let found = cosmos.god("abcd", &home).unwrap();

        let household = god(found);
        assert!(household.contains("(enthrone \"Ledger\" \"Keep billing honest\")"));
        assert!(household.contains("(yoke \"Maker\" \"Critic\")"));
        assert!(household.contains("(set-watch \"Critic\" \"900\""));
        assert!(household.contains("1 program(s)"));

        // The point: it is a program, and planning it against an empty God
        // yields exactly the rites that would rebuild the household.
        let empty = store.join("beef");
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::write(
            empty.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":[{"id":0,"name":"God","role":"manager","manager":null,"status":"idle","task":"","queue":[]}]}).to_string(),
        )
        .unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        let officiant = Officiant {
            registry: &registry,
            cosmos: &cosmos,
            universe: home.clone(),
            god: "beef".into(),
            by: "test".into(),
        };
        let casting = plan(&household, &officiant).unwrap();
        assert_eq!(
            casting
                .rites
                .iter()
                .filter(|rite| matches!(rite, crate::Rite::Invoke { .. }))
                .count(),
            2
        );
        assert!(casting
            .rites
            .iter()
            .any(|rite| matches!(rite, crate::Rite::Consecrate { .. })));
        // `(found ...)` converges on a name like every other rite: "Ledger"
        // already lives in this universe, so this plan rebuilds its household
        // and founds no second God.
        assert!(
            !casting
                .rites
                .iter()
                .any(|rite| matches!(rite, crate::Rite::Found { .. })),
            "{}",
            casting.describe()
        );
        // Somewhere it does not already live, the same text is a whole God.
        let mut other = Registry::open_in(&root.join(".universe")).unwrap();
        let elsewhere = other.create("elsewhere", "Elsewhere").unwrap();
        let rebuilding = plan(
            &household,
            &Officiant {
                registry: &other,
                cosmos: &Cosmos::read_in(&store, &other),
                universe: elsewhere,
                god: "beef".into(),
                by: "test".into(),
            },
        )
        .unwrap();
        assert!(rebuilding
            .rites
            .iter()
            .any(|rite| matches!(rite, crate::Rite::Found { .. })));

        // One being, and the universe itself, are Rebis too.
        let critic = found.being("Critic").unwrap();
        assert!(rebis_lang::parse(&being(found, critic)).is_ok());
        let whole = universe(&registry, &home, &cosmos);
        assert!(whole.contains("(in-aeon \"books\" \"tested\""));
        assert!(rebis_lang::parse(&whole).is_ok());
        std::fs::remove_dir_all(&root).ok();
    }
}
