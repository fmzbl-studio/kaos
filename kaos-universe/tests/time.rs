//! Time in the Pleroma: clocks that compose down the chain, bent by rites
//! written in the framework, bounded by the chain depth of whoever bends
//! them, and kept — like the rest of the Pleroma — as Rebis.

mod support;

use kaos_universe::dominion::{admit, chain_depth, Begetter};
use kaos_universe::time::{chain, Change, Rate, Scope, Time};
use kaos_universe::universes::Registry;
use kaos_universe::Rite;
use support::World;

fn tempo(rites: &[Rite]) -> Vec<(Scope, Change)> {
    rites
        .iter()
        .filter_map(|rite| match rite {
            Rite::Tempo { scope, change } => Some((scope.clone(), change.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn time_rites_plan_typed_converge_and_answer_their_clock() {
    let world = World::new("time-plan");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let here = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");
    world.summon("a1b2", "Scribe");
    kaos_universe::place(&registry, "a1b2", &here).unwrap();

    let planned = world
        .plan(
            &registry,
            &here,
            "a1b2",
            r#"((dilate (aeon-clock "here") "4")
                (freeze (archon-clock "Ledger"))
                (leap (angel-clock "Ledger/Scribe") "3600"))"#,
        )
        .unwrap();
    assert_eq!(
        tempo(&planned.rites),
        vec![
            (
                Scope::Aeon(here.id.clone()),
                Change::Dilate(Rate { num: 4, den: 1 })
            ),
            (Scope::Archon("a1b2".into()), Change::Freeze),
            (
                Scope::Angel {
                    god: "a1b2".into(),
                    being: "Scribe".into()
                },
                Change::Leap(3600)
            ),
        ]
    );
    for rite in &planned.rites {
        assert_eq!(&Rite::restored(&rite.saved()).unwrap(), rite);
        assert!(!rite.describe().is_empty());
    }

    // A clock is typed: an Angel where a clock belongs is refused before a
    // rite is planned.
    let error = world
        .plan(
            &registry,
            &here,
            "a1b2",
            r#"(freeze (emanate "Clerk" "Count."))"#,
        )
        .unwrap_err();
    assert!(error.contains("type mismatch"), "{error}");

    // The questions read what the mystery already bent, so the language
    // composes on them: toggle freezes a running clock, thaws a frozen one.
    let toggled = world
        .plan(
            &registry,
            &here,
            "a1b2",
            r#"((freeze (aeon-clock "here")) (toggle (aeon-clock "here")))"#,
        )
        .unwrap();
    assert_eq!(
        tempo(&toggled.rites)
            .into_iter()
            .map(|(_, change)| change)
            .collect::<Vec<_>>(),
        vec![Change::Freeze, Change::Thaw]
    );
    let gated = world
        .plan(
            &registry,
            &here,
            "a1b2",
            r#"((hasten (aeon-clock "here")) (% (is-bent (aeon-clock "here")) (decree "pace" "This Aeon runs fast; say so in reports.") '()))"#,
        )
        .unwrap();
    assert!(
        gated
            .rites
            .iter()
            .any(|rite| matches!(rite, Rite::Decree { .. })),
        "{:?}",
        gated.rites
    );

    // The world-wide words are written in the language from the rites.
    let world_stop = world
        .plan(&registry, &here, "a1b2", "(stop-the-world)")
        .unwrap();
    assert_eq!(
        tempo(&world_stop.rites),
        vec![(Scope::Pleroma, Change::Freeze)]
    );

    // Applied, a mystery cast again changes nothing: time rites converge.
    let landed = world
        .cast(
            &mut registry,
            &here,
            "a1b2",
            r#"((dilate (aeon-clock "here") "4") (freeze (archon-clock "Ledger")))"#,
        )
        .unwrap();
    assert_eq!(landed.rites.len(), 2);
    let again = world
        .plan(
            &registry,
            &here,
            "a1b2",
            r#"((dilate (aeon-clock "here") "4") (freeze (archon-clock "Ledger")))"#,
        )
        .unwrap();
    assert!(again.rites.is_empty(), "{:?}", again.rites);
    // …and restoring puts both back.
    let restored = world
        .plan(
            &registry,
            &here,
            "a1b2",
            r#"((restore (aeon-clock "here")) (wake-archon "Ledger"))"#,
        )
        .unwrap();
    assert_eq!(
        tempo(&restored.rites)
            .into_iter()
            .map(|(_, change)| change)
            .collect::<Vec<_>>(),
        vec![Change::Dilate(Rate::ONE), Change::Thaw]
    );

    // The clocks are kept as Rebis beside the registry.
    let kept = std::fs::read_to_string(registry.root.join(kaos_universe::time::FILE)).unwrap();
    assert!(
        kept.contains(&format!("(clock \"aeon:{}\" (era ", here.id)),
        "{kept}"
    );
    let time = Time::of(&registry.root);
    let archon = chain(Some(&here.id), Some("a1b2"), &[]);
    let reading = time.reading(&archon, kaos_universe::stamp());
    assert!(reading.frozen());
    assert_eq!(reading.frozen_by, Some(Scope::Archon("a1b2".into())));
    let aeon = time.reading(&chain(Some(&here.id), None, &[]), kaos_universe::stamp());
    assert!((aeon.rate - 4.0).abs() < 1e-9);
    assert!(kaos_universe::time::render(
        &registry,
        &kaos_universe::Cosmos::read_in(&world.store, &registry)
    )
    .contains("frozen"));
}

#[test]
fn abraxas_bends_time_only_as_far_as_the_chain_allows() {
    let world = World::new("time-window");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let here = registry.create("here", "Here").unwrap();
    for (mystery, allowed) in [
        (r#"(dilate (pleroma-clock) "64")"#, true),
        (r#"(dilate (pleroma-clock) "1/64")"#, true),
        (r#"(dilate (pleroma-clock) "65")"#, false),
        (r#"(dilate (pleroma-clock) "1/128")"#, false),
        (r#"(leap (pleroma-clock) "604800")"#, true),
        (r#"(leap (pleroma-clock) "604801")"#, false),
        (r#"(dilate (pleroma-clock) "fast")"#, false),
    ] {
        let planned = world.plan(&registry, &here, "", mystery);
        assert_eq!(
            planned.is_ok(),
            allowed,
            "{mystery}: {planned:?}",
            planned = planned.as_ref().map(|c| c.rites.len())
        );
    }
}

#[test]
fn a_being_bends_only_what_is_below_it_within_its_depth() {
    let world = World::new("time-dominion");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let here = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");
    world.summon("a1b2", "Scribe");
    world.found("c3d4", "Other");
    kaos_universe::place(&registry, "a1b2", &here).unwrap();
    kaos_universe::place(&registry, "c3d4", &here).unwrap();
    let catalogue = world.universe_dir();
    let ledger = kaos_universe::dominion::lineage(&catalogue);

    // An Archon stands at depth 3; an Angel straight under it at 4.
    assert_eq!(chain_depth(&world.store, &ledger, "a1b2", "0"), 3);
    assert_eq!(chain_depth(&world.store, &ledger, "a1b2", "1"), 4);

    let archon = Begetter {
        god: "a1b2".into(),
        god_name: "Ledger".into(),
        being: "0".into(),
        being_name: "Ledger".into(),
    };
    let angel = Begetter {
        god: "a1b2".into(),
        god_name: "Ledger".into(),
        being: "1".into(),
        being_name: "Scribe".into(),
    };
    let rite = |scope: Scope, change: Change| vec![Rite::Tempo { scope, change }];
    let rate = |text: &str| Change::Dilate(Rate::parse(text).unwrap());
    let own = Scope::Archon("a1b2".into());
    let scribe = Scope::Angel {
        god: "a1b2".into(),
        being: "Scribe".into(),
    };

    // The Archon: its own clock and its Angels', up to ×8 at depth 3.
    assert!(admit(&archon, &registry, &rite(own.clone(), rate("8"))).is_ok());
    assert!(admit(&archon, &registry, &rite(own.clone(), rate("1/8"))).is_ok());
    assert!(admit(&archon, &registry, &rite(scribe.clone(), Change::Freeze)).is_ok());
    let past = admit(&archon, &registry, &rite(own.clone(), rate("16"))).unwrap_err();
    assert!(past.contains("chain depth 3"), "{past}");
    // …never its Aeon's, the Pleroma's, or an Archon outside its line.
    assert!(admit(
        &archon,
        &registry,
        &rite(Scope::Aeon(here.id.clone()), rate("2"))
    )
    .is_err());
    assert!(admit(&archon, &registry, &rite(Scope::Pleroma, Change::Freeze)).is_err());
    assert!(admit(
        &archon,
        &registry,
        &rite(Scope::Archon("c3d4".into()), Change::Freeze)
    )
    .is_err());

    // The Angel: its own clock, within ×4 at depth 4 — never its Archon's.
    assert!(admit(&angel, &registry, &rite(scribe.clone(), rate("4"))).is_ok());
    assert!(admit(&angel, &registry, &rite(scribe.clone(), rate("8"))).is_err());
    assert!(admit(&angel, &registry, &rite(own, Change::Freeze)).is_err());
    assert!(admit(
        &angel,
        &registry,
        &rite(scribe, Change::Leap(kaos_universe::time::HORIZON))
    )
    .is_err());
    let _ = registry.active();
}

#[test]
fn the_logos_speaks_time_and_a_world_cast_from_it_keeps_the_same_clocks() {
    let world = World::new("time-logos");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let here = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");
    kaos_universe::place(&registry, "a1b2", &here).unwrap();
    world
        .cast(&mut registry, &here, "a1b2", r#"((dilate (aeon-clock "here") "1/2") (freeze (archon-clock "Ledger")) (leap (pleroma-clock) "60"))"#)
        .unwrap();
    let cosmos = kaos_universe::Cosmos::read_in(&world.store, &registry);
    let logos = kaos_universe::logos::speak("Fixture", &registry, &cosmos, &[]);
    assert!(
        logos
            .source
            .contains("(dilate (aeon-clock \"Here\") \"1/2\")"),
        "{}",
        logos.source
    );
    assert!(
        logos.source.contains("(freeze (archon-clock \"Ledger\"))"),
        "{}",
        logos.source
    );
    assert!(
        !logos.source.contains("(leap"),
        "a leap is history, not pattern"
    );
    assert!(logos
        .parts
        .iter()
        .any(|part| part.kind == kaos_universe::logos::Kind::Time && part.path == "Here/Ledger"));

    // Cast into an empty Pleroma, the pattern bends the new world's clocks
    // the same way — the Archon's by the name it is enthroned under.
    let empty = World::new("time-logos-empty");
    let mut fresh = Registry::open_in(&empty.universe_dir()).unwrap();
    let origin = fresh.create("here", "Here").unwrap();
    let casting = empty
        .plan(&fresh, &origin, "", &logos.source)
        .unwrap_or_else(|e| panic!("{e}\n{}", logos.source));
    let bent = tempo(&casting.rites);
    assert!(
        bent.contains(&(
            Scope::Aeon("here".into()),
            Change::Dilate(Rate { num: 1, den: 2 })
        )),
        "{bent:?}"
    );
    assert!(
        bent.contains(&(Scope::Archon("name:Ledger".into()), Change::Freeze)),
        "{bent:?}"
    );
}

#[test]
fn fates_and_lineage_are_kept_as_rebis_and_old_json_is_still_read() {
    let world = World::new("time-records");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let here = registry.create("here", "Here").unwrap();
    // A Fate decreed before Fates were Rebis is read from its JSON…
    std::fs::write(
        here.legacy_laws_path(),
        r#"{"laws":[{"name":"tone","text":"Be brief.","universe":"here","god":"","decreed":1}]}"#,
    )
    .unwrap();
    assert_eq!(kaos_universe::law::read(&here).len(), 1);
    // …and the next decree rewrites them all as Rebis.
    kaos_universe::law::decree(
        &here,
        &kaos_universe::Law::new("logs", "Keep \"logs\".\nAlways.", &here.id),
    )
    .unwrap();
    assert!(!here.legacy_laws_path().exists());
    let kept = std::fs::read_to_string(here.laws_path()).unwrap();
    assert!(kept.contains("(fate \"tone\" \"Be brief.\""), "{kept}");
    let fates = kaos_universe::law::read(&here);
    assert_eq!(
        fates.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["tone", "logs"]
    );
    assert_eq!(fates[1].text, "Keep \"logs\".\nAlways.");

    let catalogue = world.universe_dir();
    std::fs::write(
        catalogue.join("lineage.jsonl"),
        r#"{"kind":"archon","id":"c1","name":"Child","pleroma":"primordial","by_god":"p1","by_being":"0","by_name":"Parent/Parent","at":1}"#.to_string() + "\n",
    )
    .unwrap();
    kaos_universe::dominion::record(
        &catalogue,
        &kaos_universe::dominion::Begetting {
            kind: "archon".into(),
            id: "g1".into(),
            name: "Grandchild".into(),
            pleroma: "primordial".into(),
            by_god: "c1".into(),
            by_being: "0".into(),
            by_name: "Child/Child".into(),
            at: 2,
        },
    )
    .unwrap();
    let ledger = kaos_universe::dominion::lineage(&catalogue);
    assert_eq!(ledger.len(), 2);
    assert_eq!(
        kaos_universe::dominion::depth(&ledger, "g1"),
        2,
        "the old line and the new are one line"
    );
    assert!(std::fs::read_to_string(catalogue.join("lineage.rebis"))
        .unwrap()
        .starts_with("(begot \"archon\" \"g1\""));
}

#[test]
fn the_documented_time_examples_plan() {
    let world = World::new("time-docs");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let lab = registry.create("lab", "Lab").unwrap();
    world.found("a1b2", "Ledger");
    world.summon("a1b2", "Warden");
    kaos_universe::place(&registry, "a1b2", &lab).unwrap();
    for mystery in [
        r#"(dilate (aeon-clock "Lab") "4")"#,
        r#"(freeze (archon-clock "Ledger"))"#,
        r#"(leap (angel-clock "Ledger/Warden") "3600")"#,
        r#"(% (is-frozen (pleroma-clock)) (resume-the-world) '())"#,
        r#"(suspend "Ledger")"#,
        r#"(quicken "Lab" "1/2")"#,
        r#"(slow (angel-clock "Warden"))"#,
    ] {
        let planned = world
            .plan(&registry, &lab, "a1b2", mystery)
            .unwrap_or_else(|e| panic!("{mystery}: {e}"));
        assert!(
            !tempo(&planned.rites).is_empty() || mystery.contains("is-frozen"),
            "{mystery}: {:?}",
            planned.rites
        );
    }
    let dream = world
        .plan(
            &registry,
            &lab,
            "a1b2",
            r#"(fast-dream "Pricing" "Try three pricing pages." "16")"#,
        )
        .unwrap();
    assert!(
        matches!(&dream.rites[..], [Rite::Plane { .. }, Rite::InPlane { source, .. }] if source.contains("(dilate (pleroma-clock) \"16\")")),
        "{:?}",
        dream.rites
    );
}

#[test]
fn the_atlas_stands_every_part_where_the_framework_judges_it() {
    let world = World::new("time-atlas");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let here = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");
    world.summon("a1b2", "Power");
    world.summon("a1b2", "Scribe");
    // The Scribe reports to the Power, so the Power's clock stands between.
    let path = world.store.join("a1b2").join("workspace.json");
    let mut workspace: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    workspace["agents"][2]["manager"] = serde_json::json!(1);
    std::fs::write(&path, workspace.to_string()).unwrap();
    world.found("c3d4", "Child");
    kaos_universe::place(&registry, "a1b2", &here).unwrap();
    kaos_universe::place(&registry, "c3d4", &here).unwrap();
    let catalogue = world.universe_dir();
    kaos_universe::dominion::record(
        &catalogue,
        &kaos_universe::dominion::Begetting {
            kind: "archon".into(),
            id: "c3d4".into(),
            name: "Child".into(),
            pleroma: "primordial".into(),
            by_god: "a1b2".into(),
            by_being: "0".into(),
            by_name: "Ledger/Ledger".into(),
            at: 1,
        },
    )
    .unwrap();
    world
        .cast(
            &mut registry,
            &here,
            "a1b2",
            r#"((dilate (aeon-clock "here") "2") (freeze (angel-clock "Ledger/Power")))"#,
        )
        .unwrap();
    let cosmos = kaos_universe::Cosmos::read_in(&world.store, &registry);
    let atlas = kaos_universe::atlas::Atlas::read(&world.primordial(), &registry, &cosmos);
    let ledger = kaos_universe::dominion::lineage(&catalogue);
    let mut beings = 0;
    for node in atlas.nodes() {
        if let (Some(god), Some(being)) = (&node.god, node.being) {
            beings += 1;
            assert_eq!(
                node.chain,
                kaos_universe::time::chain_of(&registry, node.scope()).unwrap(),
                "{}",
                node.name
            );
            assert_eq!(
                node.depth,
                chain_depth(&world.store, &ledger, god, &being.to_string()),
                "{}",
                node.name
            );
        }
        if node.kind == kaos_universe::atlas::Kind::Archon {
            let god = node.god.as_deref().unwrap();
            assert_eq!(
                node.chain,
                kaos_universe::time::chain_of(&registry, node.scope()).unwrap()
            );
            assert_eq!(
                node.depth,
                chain_depth(&world.store, &ledger, god, "0"),
                "{}",
                node.name
            );
        }
    }
    assert_eq!(beings, 2, "the Power and the Scribe");
    let scribe = atlas
        .find(&kaos_universe::simulation::Key::Being("a1b2".into(), 2))
        .unwrap();
    assert_eq!(scribe.depth, 5);
    let reading = atlas.reading(scribe.id, kaos_universe::stamp());
    assert_eq!(
        reading.frozen_by,
        Some(Scope::Angel {
            god: "a1b2".into(),
            being: "Power".into()
        })
    );
    let child = atlas
        .find(&kaos_universe::simulation::Key::God("c3d4".into()))
        .unwrap();
    assert_eq!(child.depth, 4);
    assert!(
        (atlas.reading(child.id, kaos_universe::stamp()).rate - 2.0).abs() < 1e-9,
        "the Aeon's ×2 reaches its Archons"
    );
    // The text the CLI prints names both.
    let text = atlas.render(kaos_universe::stamp());
    assert!(text.contains("Power Power  d4 · frozen · bent"), "{text}");
}
