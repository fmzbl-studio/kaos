//! The Logos: the whole Pleroma spoken as one Rebis program. It must say
//! everything that is there, it must plan — it is a mystery in the
//! framework's own words — and every change must be one generation.

mod support;

use kaos_universe::cosmos::Cosmos;
use kaos_universe::logos::{self, Change, Kind};
use kaos_universe::universes::Registry;
use kaos_universe::{Law, Rite};
use support::World;

const TRIAGE: &str = r#"(= message (&)
  (% (judge ($ "Is this a bug report? " message))
     (ask ($ "Summarise the bug: " message))
     (ask ($ "Reply kindly to: " message))))"#;

/// A Pleroma with something of every kind in it.
fn peopled(label: &str) -> (World, Registry) {
    let world = World::new(label);
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let here = registry.create("here", "Here").unwrap();
    let origin = registry.resolve("origin").unwrap();
    registry
        .bond(
            &here,
            &origin,
            &[kaos_universe::Flow::Memory].into_iter().collect(),
        )
        .unwrap();
    world.found("a1b2", "Ledger");
    kaos_universe::place(&registry, "a1b2", &here).unwrap();
    let path = world.store.join("a1b2").join("workspace.json");
    std::fs::write(
        &path,
        serde_json::json!({"version":1,"cwd":"/tmp","network":{"links":[[2,3]]},"agents":[
            {"id":0,"name":"Ledger","role":"manager","manager":null,"status":"idle","task":"Keep the \"books\" true.","queue":[]},
            {"id":1,"name":"Ops","role":"manager","manager":0,"status":"idle","task":"Run operations.","queue":[]},
            {"id":2,"name":"Scribe","role":"worker","manager":1,"status":"idle","task":"Write the ledger.","queue":[],
             "model":"openrouter:google/gemini-2.5-flash","vigil":{"every":900,"charge":"Check the books.","last":0}},
            {"id":3,"name":"Clerk","role":"worker","manager":0,"status":"idle","task":"File receipts.","queue":[]},
            {"id":4,"name":"Triage","role":"program","manager":0,"status":"idle","task":TRIAGE,"queue":[]}
        ]})
        .to_string(),
    )
    .unwrap();
    kaos_universe::law::decree(
        &here,
        &Law::new("honest", "Never invent a figure.", &here.id),
    )
    .unwrap();
    kaos_universe::library::set_genesis(
        &here,
        "((# pleroma/emanation)\n (emanation (when-archonless \"Steward\" \"Take stock.\")))",
    )
    .unwrap();
    kaos_universe::library::save(&here, "audit", "(emanate \"Auditor\" \"Audit the books.\")")
        .unwrap();
    let registry = Registry::open_in(&world.universe_dir()).unwrap();
    (world, registry)
}

#[test]
fn the_logos_says_everything_that_is_there() {
    let (world, registry) = peopled("says");
    let cosmos = Cosmos::read_in(&world.store, &registry);
    let spoken = logos::speak("Test", &registry, &cosmos, &[]);
    let source = &spoken.source;
    rebis_lang::parse(source).unwrap_or_else(|e| panic!("{e}\n{source}"));
    for needle in [
        "(aeon \"Here\")",
        "(syzygy \"Here\" \"Origin\" \"memory\")",
        "(in-aeon \"Here\" \"honest\" \"Never invent a figure.\")",
        "(enthrone-in \"Here\" \"Ledger\" \"Keep the \\\"books\\\" true.\")",
        "(invest \"Ops\" \"Run operations.\")",
        "(emanate-under \"Ops\" \"Scribe\" \"Write the ledger.\")",
        "(ensoul \"Scribe\" \"openrouter:google/gemini-2.5-flash\")",
        "(set-watch \"Scribe\" \"900\" \"Check the books.\")",
        "(yoke \"Scribe\" \"Clerk\")",
        "(animate \"Triage\"",
        "(genesis-of \"Here\"",
        "(ritual-of \"Here\" \"audit\"",
    ] {
        assert!(source.contains(needle), "missing {needle}\n{source}");
    }
    let census = spoken.census();
    assert_eq!(census.get(&Kind::Program), Some(&1));
    assert_eq!(census.get(&Kind::Genesis), Some(&1));
    // Every part points at its own lines.
    let lines: Vec<&str> = source.lines().collect();
    for part in &spoken.parts {
        assert!(
            part.lines.0 < part.lines.1 && part.lines.1 <= lines.len(),
            "{part:?}"
        );
    }
}

#[test]
fn the_logos_plans_and_would_bring_this_pleroma_forth() {
    let (world, registry) = peopled("plans");
    let cosmos = Cosmos::read_in(&world.store, &registry);
    let spoken = logos::speak("Test", &registry, &cosmos, &[]);
    // Into an empty Pleroma: every thing it says is a seal.
    let empty = World::new("plans-empty");
    let fresh = Registry::open_in(&empty.universe_dir()).unwrap();
    let origin = fresh.resolve("origin").unwrap();
    let casting = empty
        .plan(&fresh, &origin, "", &spoken.source)
        .unwrap_or_else(|e| panic!("{e}\n{}", spoken.source));
    let has = |test: &dyn Fn(&Rite) -> bool| casting.rites.iter().any(test);
    assert!(
        has(&|r| matches!(r, Rite::Create { name } if name == "Here")),
        "{}",
        casting.describe()
    );
    assert!(has(
        &|r| matches!(r, Rite::Found { name, .. } if name == "Ledger")
    ));
    assert!(has(
        &|r| matches!(r, Rite::Decree { law, .. } if law.name == "honest")
    ));
    assert!(has(&|r| matches!(r, Rite::Bond { .. })));
    assert!(has(
        &|r| matches!(r, Rite::Invoke { name, role, .. } if name == "Triage" && role == "program")
    ));
    assert!(has(
        &|r| matches!(r, Rite::Consecrate { being, .. } if being.ends_with("Scribe"))
    ));
}

#[test]
fn every_change_is_one_generation_and_says_what_changed() {
    let (world, registry) = peopled("generations");
    let cosmos = Cosmos::read_in(&world.store, &registry);
    let (_, first) = logos::breathe("Test", &registry, &cosmos, &[]).unwrap();
    assert_eq!(first.unwrap().n, 1);
    // Nothing changed: no generation.
    let (_, same) = logos::breathe("Test", &registry, &cosmos, &[]).unwrap();
    assert!(same.is_none());
    world.summon("a1b2", "Courier");
    let cosmos = Cosmos::read_in(&world.store, &registry);
    let (_, second) = logos::breathe("Test", &registry, &cosmos, &[]).unwrap();
    let second = second.expect("a new being is a new generation");
    assert_eq!(second.n, 2);
    assert!(
        second
            .cause
            .iter()
            .any(|c| c == "+ Angel Here/Ledger/Courier"),
        "{:?}",
        second.cause
    );
    assert_eq!(logos::generations(&registry.root).len(), 2);
    let before = logos::source_of(&registry.root, 1).unwrap();
    let after = logos::source_of(&registry.root, 2).unwrap();
    assert!(logos::diff(&before, &after)
        .iter()
        .any(|(change, line)| *change == Change::Added && line.contains("Courier")));
}

/// A mind with one answer.
struct Says(&'static str);

impl kaos_universe::ritual::Mind for Says {
    fn ask(&self, _prompt: &str, _model: Option<&str>) -> Result<String, String> {
        Ok(self.0.to_string())
    }
}

#[test]
fn a_program_evolves_only_through_a_rewrite_that_passes_its_rehearsal() {
    use kaos_universe::theurgy::{self, Evolution};
    use std::time::Duration;
    let (world, registry) = peopled("evolve");
    let here = registry.resolve("here").unwrap();
    let every = Duration::from_secs(1);
    let cosmos = Cosmos::read_in(&world.store, &registry);
    let god = cosmos.gods.iter().find(|g| g.id == "a1b2").unwrap().clone();
    let triage = god.being("Triage").unwrap().clone();
    // Nothing performed yet: nothing to learn from, nothing spent.
    let resting = theurgy::evolve(
        &cosmos,
        &registry,
        &here,
        &god,
        &triage,
        &Says("unused"),
        every,
    );
    assert_eq!(resting, Ok(Evolution::Resting));
    let log = theurgy::performances_of(&god.root, "Triage");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(
        &log,
        serde_json::json!({"at": kaos_universe::stamp(), "charge": "the export button crashes",
            "said": "Thanks!", "asked": [], "rites": []})
        .to_string()
            + "\n",
    )
    .unwrap();
    // A rewrite that is not Rebis is refused and the program is unchanged.
    let broken = theurgy::evolve(
        &cosmos,
        &registry,
        &here,
        &god,
        &triage,
        &Says("WHY: x\n(% (judge"),
        every,
    );
    assert!(matches!(broken, Ok(Evolution::Rejected(_))), "{broken:?}");
    assert!(theurgy::evolved(&god.root, "Triage").is_none());
    // Too soon after that attempt.
    let early = theurgy::evolve(
        &cosmos,
        &registry,
        &here,
        &god,
        &triage,
        &Says("WHY: y\n\"hi\""),
        Duration::from_secs(3600),
    );
    assert_eq!(early, Ok(Evolution::Resting));
    std::thread::sleep(Duration::from_millis(1100));
    let better = r#"(= message (&)
  (% (judge ($ "Does this report describe broken behaviour? " message))
     (ask ($ "Summarise the bug and its steps: " message))
     (ask ($ "Reply kindly to: " message))))"#;
    let rewrite = format!("WHY: sharper gate\n```rebis\n{better}\n```");
    let answer: &'static str = Box::leak(rewrite.into_boxed_str());
    let adopted = theurgy::evolve(
        &cosmos,
        &registry,
        &here,
        &god,
        &triage,
        &Says(answer),
        every,
    );
    assert_eq!(
        adopted,
        Ok(Evolution::Adopted {
            generation: 2,
            reason: "sharper gate".into()
        })
    );
    let now = theurgy::evolved(&god.root, "Triage").unwrap();
    assert_eq!(now.program, better);
    // The Logos speaks the program as it now is.
    let spoken = logos::speak("Test", &registry, &cosmos, &[]);
    assert!(
        spoken.source.contains("broken behaviour"),
        "{}",
        spoken.source
    );
    assert!(spoken.source.contains("generation 2 of its program"));
    // Nothing performed since it evolved: it rests.
    std::thread::sleep(Duration::from_millis(1100));
    let after = theurgy::evolve(
        &cosmos,
        &registry,
        &here,
        &god,
        &triage,
        &Says(answer),
        every,
    );
    assert_eq!(after, Ok(Evolution::Resting));
}
