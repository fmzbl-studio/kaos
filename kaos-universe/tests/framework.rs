//! The framework as a contract: what the guide says a rite is, what the
//! planner accepts, and what the law module's own documentation promises.
//!
//! Abraxas is given the guide and nothing else. So the guide is not
//! documentation in the ordinary sense — it is the interface, and every gap
//! between it and the planner is spent as a refused ritual. These tests hold
//! the two together.

mod support;

use kaos_universe::universes::Registry;
use kaos_universe::Rite;
use support::{bundled_macros, is_language_refusal, World};

/// The bug this suite was written for.
///
/// A person asked Abraxas for a business plan; it wrote `(in-universe (forbid
/// …))` — one argument to a rite that takes three — and the planner refused it
/// three times over. It had been told the name `in-universe` and never told
/// how many arguments it takes, and the law module's own header told it those
/// two rites compose by nesting. Both are fixed; both are pinned here.
#[test]
fn the_guide_states_how_every_rite_is_called_not_only_what_it_is_called() {
    let guide = kaos_universe::library::guide();
    for (module, name, parameters) in bundled_macros() {
        let signature = if parameters.is_empty() {
            format!("({name})")
        } else {
            format!("({name} {})", parameters.join(" "))
        };
        assert!(
            guide.contains(&signature),
            "the guide must publish {signature} from {module}, or a model can only guess its arity"
        );
    }
    // And the shape of the answer, not just its contents: a reader sees the
    // call, never a bare word standing in for one.
    assert!(
        guide.contains("(forbid name what) : Name × Text → Fate — a named prohibition."),
        "and what calling it does, beside how it is called"
    );
    assert!(
        guide.contains("(constitution)"),
        "a rite with no arguments still reads as a call"
    );
}

/// Every rite in the framework, called at exactly the arity the guide
/// publishes, gets past the language.
///
/// It may still be refused — `(place god where)` with a made-up God is a
/// refusal the planner *should* make. What it must never do is refuse on
/// arity or type, because that would mean the guide describes a framework
/// that does not exist.
#[test]
fn every_rite_in_the_framework_plans_at_the_arity_the_guide_publishes() {
    let world = World::new("arity");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");

    for (module, name, parameters) in bundled_macros() {
        // A gathering parameter (`,rest`) has no fixed arity; one argument in
        // the gathering position is a well-formed call of it.
        let arguments: Vec<String> = parameters
            .iter()
            .map(|parameter| format!("{:?}", parameter.trim_start_matches(',')))
            .collect();
        let source = format!("((# pleroma) ({name} {}))", arguments.join(" "));
        match world.plan(&registry, &home, "a1b2", &source) {
            Ok(_) => {}
            Err(error) => assert!(
                !is_language_refusal(&error),
                "{module} publishes ({name} {}) but the planner will not read that call: {error}",
                parameters.join(" ")
            ),
        }
    }
}

/// A law has a voice and a reach, and the module says they compose. They do.
#[test]
fn a_laws_voice_goes_inside_any_of_its_reaches() {
    let world = World::new("voices");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    let there = registry.create("there", "There").unwrap();
    world.found("a1b2", "Ledger");

    // Into one named universe, from another.
    let cast = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((# pleroma/fate) (in-aeon "there" "invention" (prohibition "invent a figure")))"#,
        )
        .expect("a voice inside a reach is a law");
    let Some(Rite::Decree { universe, law }) = cast.rites.first() else {
        panic!("expected one decree, got {:?}", cast.rites);
    };
    assert_eq!(universe, &there.id, "it lands where the reach named");
    assert!(law.text.starts_with("Never invent a figure."));

    // Into every universe there is.
    let cast = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((# pleroma/fate) (in-every-aeon "handoff" (obligation "say what you did not check")))"#,
        )
        .expect("the multiverse-wide reach takes a voice too");
    assert_eq!(
        cast.rites.len(),
        registry.all().len(),
        "every universe that exists is legislated, including origin"
    );
    assert!(cast.rites.iter().all(|rite| matches!(
        rite,
        Rite::Decree { law, .. } if law.text.starts_with("Before reporting work as complete,")
    )));

    // Every voice the module defines is usable this way, and none of them is
    // castable on its own — a sentence decrees nothing.
    for voice in [
        r#"(prohibition "invent a figure")"#,
        r#"(obligation "say what you did not check")"#,
        r#"(preference "a test" "an assurance")"#,
        r#"(gate "it is tested" "a command output")"#,
        r#"(ceiling "model calls" "50")"#,
        r#"(manner "lead with the outcome")"#,
    ] {
        let placed = format!(r#"((# pleroma/fate) (in-aeon "here" "rule" {voice}))"#);
        let casting = world
            .plan(&registry, &home, "a1b2", &placed)
            .unwrap_or_else(|error| panic!("{voice} must compose into a reach: {error}"));
        assert_eq!(casting.rites.len(), 1, "{voice}");

        let alone = format!("((# pleroma/fate) {voice})");
        assert!(
            world.plan(&registry, &home, "a1b2", &alone).is_err(),
            "{voice} is a sentence, not a rite; casting one must change nothing"
        );
    }
}

/// The six shortcuts are exactly their voice, decreed here. If they ever drift
/// apart, a person reading `(forbid …)` and a person reading `(decree …
/// (prohibition …))` are being told two different things.
#[test]
fn a_shortcut_says_the_same_sentence_as_the_voice_it_stands_for() {
    let world = World::new("shortcuts");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");

    let text = |source: &str| -> String {
        let casting = world
            .plan(&registry, &home, "a1b2", source)
            .unwrap_or_else(|error| panic!("{source}: {error}"));
        match casting.rites.first() {
            Some(Rite::Decree { law, .. }) => law.text.clone(),
            other => panic!("{source} planned {other:?}"),
        }
    };

    for (shortcut, spelled_out) in [
        (
            r#"(forbid "n" "invent a figure")"#,
            r#"(decree "n" (prohibition "invent a figure"))"#,
        ),
        (
            r#"(require "n" "say what you did not check")"#,
            r#"(decree "n" (obligation "say what you did not check"))"#,
        ),
        (
            r#"(prefer "n" "a test" "an assurance")"#,
            r#"(decree "n" (preference "a test" "an assurance"))"#,
        ),
        (
            r#"(verify "n" "it is tested" "a command output")"#,
            r#"(decree "n" (gate "it is tested" "a command output"))"#,
        ),
        (
            r#"(budget "n" "model calls" "50")"#,
            r#"(decree "n" (ceiling "model calls" "50"))"#,
        ),
        (
            r#"(speak "n" "lead with the outcome")"#,
            r#"(decree "n" (manner "lead with the outcome"))"#,
        ),
    ] {
        assert_eq!(
            text(&format!("((# pleroma/fate) {shortcut})")),
            text(&format!("((# pleroma/fate) {spelled_out})")),
            "{shortcut} must be {spelled_out}"
        );
    }
}

/// The example written in the law module's own header is cast, not read. A
/// comment that cannot run is how this suite's original bug was taught to a
/// model in the first place.
#[test]
fn the_example_in_the_law_modules_header_is_a_ritual_that_plans() {
    let world = World::new("header");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");

    let module =
        kaos_universe::library::bundled("pleroma/fate").expect("the fate module is bundled");
    let examples: Vec<String> = module
        .lines()
        .take_while(|line| line.starts_with(';'))
        .filter_map(|line| {
            line.trim_start_matches(';')
                .trim()
                .strip_prefix('(')
                .map(|rest| format!("({rest}"))
        })
        .filter(|line| line.ends_with(')'))
        .collect();
    assert!(
        !examples.is_empty(),
        "the header must show at least one call, since that is what a model copies"
    );
    for example in examples {
        let source = format!("((# pleroma/fate) {example})");
        world
            .plan(&registry, &home, "a1b2", &source)
            .unwrap_or_else(|error| {
                panic!("the header shows {example}, which does not plan: {error}")
            });
    }
}

/// The constitution is four laws and nothing else, and casting it twice leaves
/// four — the convergence every rite in this framework promises.
#[test]
fn the_constitution_is_four_laws_however_many_times_it_is_cast() {
    let world = World::new("constitution");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");

    let source = "((# pleroma/fate) (constitution))";
    for _ in 0..2 {
        world
            .cast(&mut registry, &home, "a1b2", source)
            .expect("a constitution lands");
    }
    let laws = kaos_universe::law::read(&home);
    assert_eq!(
        laws.len(),
        4,
        "{:?}",
        laws.iter().map(|law| &law.name).collect::<Vec<_>>()
    );
    for name in ["evidence", "handoff", "invention", "plainly"] {
        assert!(laws.iter().any(|law| law.name == name), "missing {name}");
    }
}

/// Every worked example the guide publishes plans, in a universe shaped the
/// way the example says it is.
///
/// Abraxas copies these; an example the planner refuses would be an attempt
/// spent per consultation, forever, on a mistake the framework taught it.
#[test]
fn every_example_the_guide_publishes_is_a_ritual_that_plans() {
    let world = World::new("examples");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    // The God the third example addresses, with the being it charges: the
    // example is about work that already exists, so the state must show it.
    world.found("a1b2", "Ledger");
    world.summon("a1b2", "Ledger Maker");

    for (caption, ritual) in kaos_universe::library::EXAMPLE_RITUALS {
        let casting = world
            .plan(&registry, &home, "a1b2", ritual)
            .unwrap_or_else(|error| {
                panic!("the guide publishes this under {caption:?} and it does not plan: {error}\n{ritual}")
            });
        assert!(
            !casting.rites.is_empty() || ritual.contains("genesis"),
            "an example that plans to nothing teaches nothing: {caption}"
        );
    }

    // And the guide prints every one of them, or the suite is checking rituals
    // nobody is shown.
    let guide = kaos_universe::library::guide();
    for (caption, ritual) in kaos_universe::library::EXAMPLE_RITUALS {
        assert!(guide.contains(caption.lines().next().unwrap_or(caption).trim()));
        assert!(guide.contains(ritual.lines().last().unwrap_or(ritual).trim()));
    }
}

/// A scope holds over a whole arrangement, not over one prompt.
///
/// `(in-archon G (pantheon …))` was refused with "a ritual fires no models",
/// because the scope was a field written onto a single rendered prompt and a
/// composed rite is not one prompt — so the only rites that could be aimed at
/// another God were the ones nobody needs to aim. The scope is now a pair of
/// rites around the work, and every arrangement fits inside it.
#[test]
fn a_composed_rite_can_be_scoped_to_a_god() {
    let world = World::new("scope");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Origin");

    for (shape, least) in [
        (
            r#"(in-archon "Loom" (pantheon "Loom Team" "Weave the framework."))"#,
            5,
        ),
        (
            r#"(in-archon "Loom" (watcher "Loom Watch" "600" "Watch the weave."))"#,
            2,
        ),
        (
            r#"(in-archon "Loom" (council "Loom Bench" "Judge the design." "Reader" "Writer" "Breaker"))"#,
            6,
        ),
    ] {
        let source = format!(r#"((enthrone "Loom" "Weave it.") {shape})"#);
        let casting = world
            .plan(&registry, &home, "a1b2", &source)
            .unwrap_or_else(|error| panic!("{shape} must scope: {error}"));
        assert!(
            casting.rites.len() > least,
            "{shape} planned only {} rites",
            casting.rites.len()
        );
        // The scope itself changes nothing: it says who the rites are for.
        assert!(
            !casting
                .rites
                .iter()
                .any(|rite| format!("{rite:?}").to_lowercase().contains("scope")),
            "a scope is not a deed"
        );
    }

    // Opened and closed by hand, a scope covers a whole section and then ends.
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((enthrone "Loom" "Weave it.")
                (enter-archon "Loom")
                (emanate-under "Loom" "Loom Seer" "Find out.")
                (emanate-under "Loom" "Loom Maker" "Build.")
                (leave-archon)
                (emanate "Origin Scribe" "Write it down."))"#,
        )
        .expect("a hand-opened scope plans");
    assert_eq!(casting.rites.len(), 4, "{:?}", casting.rites);
}

/// A household founded in this ritual is addressable in the rest of it.
///
/// Summoning two beings under a God three lines above and then binding them is
/// one thought; it was refused, because the bind resolved against the
/// officiating God rather than the God the beings were born under.
#[test]
fn a_household_this_ritual_founded_is_addressable_without_repeating_its_god() {
    let world = World::new("household");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Origin");

    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((aeon "Rebirth")
                (enthrone-in "Rebirth" "Loom" "Weave the framework.")
                (in-archon "Loom" (emanate-under "Loom" "Loom Seer" "Find out."))
                (in-archon "Loom" (emanate-under "Loom" "Loom Maker" "Build."))
                (yoke "Loom Seer" "Loom Maker")
                (command "Loom Maker" "Begin with the rites."))"#,
        )
        .expect("the household it just wrote is its own to address");
    assert!(casting
        .rites
        .iter()
        .any(|rite| matches!(rite, Rite::Bind { .. })));

    // Ambiguity is still refused: a name two Gods both answer to is not
    // resolved by guessing which one was meant.
    let error = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((enthrone "Loom" "Weave.")
                (enthrone "Anvil" "Forge.")
                (in-archon "Loom" (emanate-under "Loom" "Seer" "Find out."))
                (in-archon "Anvil" (emanate-under "Anvil" "Seer" "Find out."))
                (command "Seer" "Begin."))"#,
        )
        .expect_err("two Seers must be told apart by hand");
    assert!(error.contains("Seer"), "{error}");
}

/// The ritual five consultations could not write, as one rite.
///
/// "Try this properly, somewhere it cannot break anything" is a universe AND a
/// team, and asking for it by hand is a universe, a founding, three summons,
/// two binds and a scope around all of them.
#[test]
fn a_descent_is_a_universe_a_god_and_its_team_in_one_call() {
    let world = World::new("descent");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Origin");

    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((descent "Rebirth" "Rebuild the framework so it expresses Rebis."))"#,
        )
        .expect("a descent plans");

    assert!(casting
        .rites
        .iter()
        .any(|rite| matches!(rite, Rite::Create { .. })));
    assert!(casting
        .rites
        .iter()
        .any(|rite| matches!(rite, Rite::Found { .. })));
    assert!(casting
        .rites
        .iter()
        .any(|rite| matches!(rite, Rite::Bond { .. })));
    assert_eq!(
        casting
            .rites
            .iter()
            .filter(|rite| matches!(rite, Rite::Invoke { .. }))
            .count(),
        3,
        "a seer, a maker and a critic"
    );
    assert_eq!(
        casting
            .rites
            .iter()
            .filter(|rite| matches!(rite, Rite::Bind { .. }))
            .count(),
        2
    );
}

/// The framework's prompts weave a person's own words — an objective, a law's
/// text, an announcement, terms — into prose the framework wrote. A sentence
/// woven in the middle reads "…the changelog honest.. Work from…" when the
/// person's sentence carries its own period, so every weave puts the person's
/// words last, after a label, where a trailing period is prose and a doubled
/// one is a seam. This pins the whole library: the prompt-bearing rites
/// (invoke, charge) and the vigil a guardian consecrates must end in the
/// person's words or in framework punctuation, never in framework prose
/// welded on after them.
#[test]
fn the_library_ends_every_prompt_in_the_persons_sentence_never_in_its_own_prose() {
    let world = World::new("prompts");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Origin");

    // Every user-carried slot ends with a period, so a seam can only read "..".
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((pantheon "Docs" "Keep the changelog honest.")
                (guardian "Docs Warden" "900" "tested" "Every change ships with a test that failed before it.")
                (age "Evidence" "proof" "a dry run against a copy, read and attached" "Nothing ships on assertion from today.")
                (emanate "Scribe" "Keep the notes.")
                (emanate "Editor" "Edit the notes.")
                (covenant "Scribe" "Editor" "findings are shared before code is written."))"#,
        )
        .expect("a pantheon, a guardian, an age and a covenant plan together");

    let prompts: Vec<String> = casting
        .rites
        .iter()
        .filter_map(|rite| match rite {
            Rite::Invoke { domain, .. } => Some(domain.clone()),
            Rite::Charge { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect();
    assert!(
        prompts.len() >= 7,
        "a pantheon, a guardian and a covenant between them carry the prompts: {prompts:?}"
    );
    for prompt in &prompts {
        assert!(
            !prompt.contains(".."),
            "a doubled period means user prose was woven mid-sentence: {prompt:?}"
        );
        assert!(
            prompt.ends_with('.'),
            "every prompt ends in the person's sentence, not framework prose: {prompt:?}"
        );
    }

    // The guardian's audit prompt — the vigil — carries the law's text too.
    let vigil = casting
        .rites
        .iter()
        .filter_map(|rite| match rite {
            Rite::Consecrate { vigil, .. } => Some(vigil.charge.clone()),
            _ => None,
        })
        .next()
        .expect("a guardian consecrates a watcher");
    assert!(
        vigil.ends_with("a test that failed before it."),
        "the audit prompt ends in the law's text, verbatim: {vigil:?}"
    );
}

/// Every ritual the docs publish (a ```` ```rebis ritual ```` fence in
/// PLEROMA.md or UNIVERSE.md) plans — except an example the prose shows being
/// refused, which says so with `refused` beside it.
#[test]
fn every_ritual_the_docs_publish_plans() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs");
    let world = World::new("doc-rituals");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");
    // The Angel the providence example addresses, as the guide's own do.
    world.summon("a1b2", "Scout");
    let mut planned = 0;
    for name in ["PLEROMA.md", "UNIVERSE.md"] {
        let text = std::fs::read_to_string(docs.join(name)).unwrap();
        let mut ritual: Option<(usize, Vec<&str>)> = None;
        for (number, line) in text.lines().enumerate() {
            match ritual.as_mut() {
                None if line.trim() == "```rebis ritual" => ritual = Some((number + 2, Vec::new())),
                None => {}
                Some(_) if line.trim() == "```" => {
                    let (at, body) = ritual.take().unwrap();
                    let source = body.join("\n");
                    if source.contains("refused") {
                        continue;
                    }
                    if kaos_universe::ritual::thinks(&source) {
                        // A mystery that thinks is enacted, with a mind that
                        // says yes to every verdict and something to every ask.
                        world
                            .enact(
                                &registry,
                                &home,
                                "a1b2",
                                &source,
                                std::rc::Rc::new(Agreeable),
                                64,
                            )
                            .unwrap_or_else(|error| {
                                panic!("{name}:{at} does not enact: {error}\n{source}")
                            });
                    } else {
                        world
                            .plan(&registry, &home, "a1b2", &source)
                            .unwrap_or_else(|error| {
                                panic!("{name}:{at} does not plan: {error}\n{source}")
                            });
                    }
                    planned += 1;
                }
                Some((_, body)) => body.push(line),
            }
        }
    }
    assert!(planned >= 3, "the docs publish rituals: {planned}");
}

/// A mind for documentation examples: yes to every verdict, a plain sentence
/// to every other question.
struct Agreeable;

impl kaos_universe::ritual::Mind for Agreeable {
    fn ask(&self, prompt: &str, _model: Option<&str>) -> Result<String, String> {
        Ok(if prompt.contains("1 for yes") {
            "1".into()
        } else {
            "Keep the work honest and report what you checked.".into()
        })
    }
}

/// `link` joins two Angels of different Archons: each is charged with an
/// introduction naming the other and how to reach it. A yoke cannot do this;
/// it binds two beings of one Archon.
#[test]
fn link_introduces_angels_of_different_archons_to_each_other() {
    let world = World::new("link");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");
    world.found("c3d4", "Shop");
    registry.place("a1b2", &home).unwrap();
    registry.place("c3d4", &home).unwrap();
    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            r#"((# pleroma) (link "Ledger" "Shop"))"#,
        )
        .expect("link plans");
    let charges: Vec<_> = casting
        .rites
        .iter()
        .filter_map(|rite| match rite {
            Rite::Charge { god, message, .. } => Some((god.as_str(), message.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(charges.len(), 2, "{:?}", casting.rites);
    assert_eq!(charges[0].0, "a1b2");
    assert!(
        charges[0].1.contains("LINKED: you may reach Shop directly"),
        "{}",
        charges[0].1
    );
    assert!(charges[0].1.contains("kaos pleroma send 'Shop'"));
    assert!(charges[0].1.contains("--from 'Ledger'"));
    assert_eq!(charges[1].0, "c3d4");
    assert!(charges[1].1.contains("you may reach Ledger directly"));
}

/// Imaginary planes are rites like any other: typed, planned all-or-nothing,
/// converging on a name, and carried whole on the wire.
#[test]
fn planes_are_framework_rites() {
    let world = World::new("planes");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let home = registry.create("here", "Here").unwrap();
    world.found("a1b2", "Ledger");

    let casting = world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(= p (plane \"Trial\") (in-plane p '(aeon \"Dreamscape\")))",
        )
        .unwrap();
    assert!(
        matches!(&casting.rites[..], [Rite::Plane { name, .. }, Rite::InPlane { plane, source }]
        if name == "Trial" && plane == "trial" && source.contains("(aeon \"Dreamscape\")")),
        "{:?}",
        casting.rites
    );
    assert!(!casting.destructive(), "only imaginary work is ever lost");
    assert!(
        casting.imaginary(),
        "a plan only of planes is the sandbox, applied without asking"
    );
    let mixed = world
        .plan(
            &registry,
            &home,
            "a1b2",
            "((plane \"Trial\") (aeon \"Real\"))",
        )
        .unwrap();
    assert!(
        !mixed.imaginary(),
        "anything real in it and it waits for acceptance like any plan"
    );

    // Opened twice in one mystery, one plane; a mystery cast in a plane that
    // was never opened is refused before anything happens.
    let twice = world
        .plan(
            &registry,
            &home,
            "a1b2",
            "((plane \"Trial\") (plane \"trial\"))",
        )
        .unwrap();
    assert_eq!(twice.rites.len(), 1);
    assert!(world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(in-plane \"nowhere\" '(aeon \"X\"))"
        )
        .is_err());

    // Found in a live turn: a typed mistake inside the plane's mystery is
    // refused while it can still be repaired, not after it lands. Something
    // that only exists in the plane is not a mistake.
    let typed = world.plan(&registry, &home, "a1b2",
        "(= p (plane \"Trial\") (in-plane p '((= s (enthrone \"Scout\" \"Count.\") (command s \"Count now.\")))))");
    let why = typed.unwrap_err();
    assert!(why.contains("type mismatch"), "{why}");
    assert!(world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(= p (plane \"Trial\") (in-plane p '(command \"OnlyInThePlane/Angel\" \"Go.\")))"
        )
        .is_ok());
    assert!(
        world
            .plan(&registry, &home, "a1b2", "(wake \"nowhere\")")
            .unwrap()
            .rites
            .is_empty(),
        "waking from nothing converges"
    );

    // The quick experiment composes the two.
    let dream = world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(dream \"Scout\" \"Survey the plane.\")",
        )
        .unwrap();
    assert!(
        matches!(&dream.rites[..], [Rite::Plane { .. }, Rite::InPlane { source, .. }] if source.contains("enthrone"))
    );

    // The type is checked: a plane where an Aeon belongs is refused.
    assert!(world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(place \"Ledger\" (plane \"Trial\"))"
        )
        .is_err());

    for rite in casting.rites.iter().chain(&dream.rites) {
        assert_eq!(&Rite::restored(&rite.saved()).unwrap(), rite);
    }
    assert!(kaos_universe::library::guide().contains("(in-plane plane mystery)"));

    // The generator is one of its patterns: (breathe) is a rite, and a
    // pattern unfolds into a blank plane — a world from nothing but it.
    let breath = world
        .plan(&registry, &home, "a1b2", "((breathe) (breathe))")
        .unwrap();
    assert!(
        matches!(&breath.rites[..], [Rite::Breathe]),
        "one breath per mystery"
    );
    let unfold = world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(unfold \"Seed\" '(aeon \"Grown\"))",
        )
        .unwrap();
    assert!(
        matches!(&unfold.rites[..], [Rite::Plane { blank: true, .. }, Rite::InPlane { source, .. }] if source.contains("Grown"))
    );
    assert!(unfold.imaginary() && breath.imaginary());

    // A part is a pattern of its own: an Archon read out of the Logos and
    // grown alone in a blank plane.
    let part = world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(unfold-pattern \"Small\" \"Origin/Ledger\")",
        )
        .unwrap();
    assert!(
        matches!(&part.rites[..], [Rite::Plane { blank: true, .. }, Rite::InPlane { source, .. }]
        if source.contains("(enthrone-in \"Origin\" \"Ledger\"") && source.contains("(breathe)")),
        "{:?}",
        part.rites
    );
    assert!(world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(unfold-pattern \"Small\" \"Nowhere/At all\")"
        )
        .is_err());

    // The generators are patterns too: the Demiurge, and Abraxas's standing
    // work — typed, converging, and never mistaken for sandbox work.
    let generators = world
        .plan(
            &registry,
            &home,
            "a1b2",
            "((demiurge) (demiurge) (abraxas-every \"3600\" \"Recount the invoices.\"))",
        )
        .unwrap();
    assert!(
        matches!(&generators.rites[..], [Rite::Demiurge, Rite::AbraxasEvery { every: 3600, task }] if task == "Recount the invoices.")
    );
    assert!(
        !generators.imaginary(),
        "raising a real host is not sandbox work"
    );
    assert!(world
        .plan(
            &registry,
            &home,
            "a1b2",
            "(abraxas-every \"5\" \"Too often.\")"
        )
        .is_err());
    for rite in &generators.rites {
        assert_eq!(&Rite::restored(&rite.saved()).unwrap(), rite);
    }
}

/// Every Logos ends with the act that speaks it, and pairs Aeons only after
/// every Aeon stands — so it casts into an empty Pleroma whatever the order
/// its Aeons were made in.
#[test]
fn the_logos_speaks_itself_and_unfolds_from_nothing() {
    let world = World::new("logos-fixed");
    let mut registry = Registry::open_in(&world.universe_dir()).unwrap();
    let first = registry.create("first", "First").unwrap();
    let later = registry.create("later", "Later").unwrap();
    registry
        .bond(
            &first,
            &later,
            &kaos_universe::universes::Flow::parse_set("memory").unwrap(),
        )
        .unwrap();
    let cosmos = kaos_universe::cosmos::Cosmos::read_in(&world.store, &registry);
    let logos = kaos_universe::logos::speak("Fixture", &registry, &cosmos, &[]);
    assert!(
        logos.source.trim_end().ends_with("(breathe)\n)"),
        "{}",
        logos.source
    );
    let aeon = logos.source.find("(aeon \"Later\")").unwrap();
    let syzygy = logos.source.find("(syzygy").unwrap();
    assert!(
        syzygy > aeon,
        "a syzygy names only Aeons that already stand"
    );

    let empty = World::new("logos-fixed-empty");
    let mut fresh = Registry::open_in(&empty.universe_dir()).unwrap();
    let origin = fresh.create("here", "Here").unwrap();
    let casting = empty.plan(&fresh, &origin, "", &logos.source).unwrap();
    assert!(casting
        .rites
        .iter()
        .any(|rite| matches!(rite, Rite::Breathe)));
}
