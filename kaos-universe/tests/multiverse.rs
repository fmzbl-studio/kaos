//! The multiverse, end to end and on disk.
//!
//! Two multiverses are supposed to share nothing. That is one sentence and
//! four separate invariants — separate directories, separate registries,
//! separate laws and memory, and exactly one home per God — and each of them
//! is broken by a different mistake. These tests hold all four at once,
//! through the real files, because every one of the defects this suite was
//! written against passed a unit test on a Registry in isolation.

mod support;

use kaos_universe::multiverse::PRIMORDIAL;
use kaos_universe::universes::{Flow, ORIGIN};
use kaos_universe::{law, Catalog, Gods, Law, Rite};
use support::World;

/// A God belongs to exactly one place in the chain, whichever surface moved
/// it there.
///
/// A registry can only expel a God from its *own* universes, so placing one
/// without sweeping the other multiverses leaves it a member of two. Nothing
/// errors; `home_of` simply starts answering with whichever multiverse was
/// catalogued first, and that decides — silently — whose laws bind that God's
/// beings and whose memory they read.
#[test]
fn a_god_placed_in_one_multiverse_stops_belonging_to_every_other() {
    let world = World::new("claim");
    let mut catalog = world.catalog();
    let primordial = world.primordial();
    let far = catalog.create("Far Shore").unwrap();
    world.found("a1b2", "Ledger");

    // It starts out on the far shore.
    let far_registry = far.registry().unwrap();
    let far_origin = far_registry.resolve(ORIGIN).unwrap();
    kaos_universe::place(&far_registry, "a1b2", &far_origin).unwrap();
    assert_eq!(world.catalog().home_of("a1b2").id, far.id);

    // Moving it home must take it off the far shore — and this is the
    // direction that used to fail, because the primordial multiverse's
    // registry *is* the catalogue's own directory, so looking for the
    // catalogue one level above it landed beside the God store instead.
    let mut here = primordial.registry().unwrap();
    let books = here.create("books", "Books").unwrap();
    kaos_universe::place(&here, "a1b2", &books).unwrap();

    assert_eq!(world.catalog().home_of("a1b2").id, PRIMORDIAL);
    assert_eq!(
        far.registry().unwrap().placements().get("a1b2"),
        None,
        "the far shore must have let go of it"
    );
    assert_eq!(
        here.placements().get("a1b2").map(String::as_str),
        Some("books")
    );
}

/// And the sweep must not invent a catalogue while it looks for one.
///
/// Reading the parent of a registry root unconditionally opens a catalogue at
/// the God store for the primordial multiverse — one directory too high —
/// where it creates a second `catalog.json` that knows about nothing. The
/// God store holds God workspaces and the one `.universe` beside them.
#[test]
fn placing_a_god_never_writes_a_catalogue_beside_the_god_store() {
    let world = World::new("stray");
    let mut registry = world.primordial().registry().unwrap();
    let books = registry.create("books", "Books").unwrap();
    world.found("a1b2", "Ledger");

    kaos_universe::place(&registry, "a1b2", &books).unwrap();

    assert!(
        !world.store.join("catalog.json").exists(),
        "the catalogue lives in .universe, and there is only one of it"
    );
    // The one catalogue is written where the universes are, and only once
    // there is something in it a bare install does not already imply.
    world.catalog().create("Far Shore").unwrap();
    assert!(world.universe_dir().join("catalog.json").exists());
    assert!(!world.store.join("catalog.json").exists());
}

/// The `(place …)` rite and the terminal's `kaos pleroma place` are the same
/// operation. They were not: one swept the other multiverses, the other did
/// not, so which surface you used decided which laws a God read afterwards.
#[test]
fn the_place_rite_moves_a_god_exactly_as_the_terminal_does() {
    let world = World::new("parity");
    let mut catalog = world.catalog();
    let far = catalog.create("Far Shore").unwrap();
    let far_registry = far.registry().unwrap();
    let far_origin = far_registry.resolve(ORIGIN).unwrap();

    let mut here = world.primordial().registry().unwrap();
    let books = here.create("books", "Books").unwrap();

    for god in ["a1b2", "beef"] {
        world.found(god, god);
        kaos_universe::place(&far_registry, god, &far_origin).unwrap();
    }

    // One by the terminal's path, one by a ritual's.
    kaos_universe::place(&here, "a1b2", &books).unwrap();
    let landed = world
        .cast(
            &mut here,
            &books,
            "a1b2",
            r#"((# pleroma/aeons) (place "beef" "books"))"#,
        )
        .expect("the place rite lands");
    assert!(landed
        .rites
        .iter()
        .any(|rite| matches!(rite, Rite::Place { god, .. } if god == "beef")));

    let catalog = world.catalog();
    assert_eq!(catalog.home_of("a1b2").id, catalog.home_of("beef").id);
    assert_eq!(catalog.home_of("beef").id, PRIMORDIAL);
    let far_registry = far.registry().unwrap();
    assert!(
        far_registry.placements().is_empty(),
        "both surfaces empty the far shore, or they are not the same operation"
    );
}

/// A multiverse's directory is a sibling of the primordial multiverse's
/// universes, because the primordial multiverse *is* that directory. So a
/// multiverse named after a universe that already exists must not move into
/// its folder and open a second registry on top of it.
#[test]
fn a_multiverse_never_moves_into_a_universes_directory() {
    let world = World::new("collision");
    let mut here = world.primordial().registry().unwrap();
    let books = here.create("books", "Books").unwrap();
    law::decree(&books, &Law::new("tested", "Ship tests.", &books.id)).unwrap();

    let mut catalog = world.catalog();
    for name in ["Books", "Origin"] {
        let made = catalog.create(name).unwrap();
        assert_ne!(
            made.root, books.root,
            "{name} took the books universe's folder"
        );
        assert_ne!(
            made.root,
            here.resolve(ORIGIN).unwrap().root,
            "{name} took origin's folder"
        );
        assert_eq!(
            made.registry().unwrap().all().len(),
            1,
            "{name} starts with nothing but its own origin"
        );
    }
    // And the universe it was named after is untouched.
    assert_eq!(law::read(&here.resolve("books").unwrap()).len(), 1);
}

/// Anything holding a registry can find the catalogue above it and say which
/// multiverse it is — including when the registry is the primordial one,
/// which is the case that has no folder of its own.
#[test]
fn a_registry_can_name_the_multiverse_it_belongs_to() {
    let world = World::new("around");
    let mut catalog = world.catalog();
    let far = catalog.create("Far Shore").unwrap();

    let (_, found) = Catalog::around(&world.primordial().root).unwrap();
    assert_eq!(found.id, PRIMORDIAL);
    let (_, found) = Catalog::around(&far.root).unwrap();
    assert_eq!(found.id, far.id);
    assert!(
        Catalog::around(&world.store.join("nowhere")).is_err(),
        "a directory that is not a multiverse is not silently treated as one"
    );
}

/// Separate worlds: a law decreed in one multiverse binds nobody in the other,
/// a fact remembered in one is unreadable from the other, and neither one can
/// so much as resolve the other's universes.
#[test]
fn two_multiverses_share_no_universe_no_law_and_no_memory() {
    let world = World::new("apart");
    let mut catalog = world.catalog();
    let far = catalog.create("Far Shore").unwrap();

    let mut here = world.primordial().registry().unwrap();
    let books = here.create("books", "Books").unwrap();
    law::decree(&books, &Law::new("tested", "Ship tests.", &books.id)).unwrap();
    kaos_universe::Chronicle::open(&books)
        .remember(&kaos_universe::Fact::new(
            &books.id,
            "books",
            "shipped",
            "a release",
            "",
        ))
        .unwrap();

    let far_registry = far.registry().unwrap();
    assert!(far_registry.resolve("books").is_err());
    let far_origin = far_registry.resolve(ORIGIN).unwrap();
    assert!(law::in_force(&far_registry, &far_origin).is_empty());
    assert_eq!(kaos_universe::Chronicle::open(&far_origin).len(), 0);

    // Nor can a bond reach across: `books` is not a name the far shore's
    // registry can resolve, so there is nothing there to bond to.
    assert!(far_registry.resolve(&books.id).is_err());
    assert!(far_registry.bonds_from(&far_origin.id).is_empty());
}

/// Dissolving one multiverse takes its universes and its files, leaves every
/// other multiverse alone, and hands back the Gods it displaced rather than
/// deleting them — a God is a workspace with work in it.
#[test]
fn dissolving_a_multiverse_displaces_its_gods_and_touches_no_other() {
    let world = World::new("dissolve");
    let mut catalog = world.catalog();
    let far = catalog.create("Far Shore").unwrap();
    let keep = catalog.create("Kept").unwrap();

    let far_registry = far.registry().unwrap();
    let far_origin = far_registry.resolve(ORIGIN).unwrap();
    law::decree(
        &far_origin,
        &Law::new("quiet", "Report failures only.", &far_origin.id),
    )
    .unwrap();
    world.found("a1b2", "Ledger");
    kaos_universe::place(&far_registry, "a1b2", &far_origin).unwrap();

    let keep_registry = keep.registry().unwrap();
    law::decree(
        &keep_registry.resolve(ORIGIN).unwrap(),
        &Law::new("kept", "Stay.", ORIGIN),
    )
    .unwrap();

    let displaced = catalog.dissolve(&far).unwrap();
    assert_eq!(displaced, vec!["a1b2".to_string()]);
    assert!(!far.root.exists());
    assert!(
        world.store.join("a1b2").join("workspace.json").exists(),
        "the God's own work survives its universe"
    );
    assert_eq!(
        law::read(&keep.registry().unwrap().resolve(ORIGIN).unwrap()).len(),
        1,
        "the other multiverse is untouched"
    );
    assert_eq!(world.catalog().all().len(), 2);
    assert_eq!(world.catalog().open_one().id, PRIMORDIAL);
}

/// A sandbox, cast as one ritual, is a whole working corner of the multiverse:
/// its own universe, its own God, and a memory bond home so what it learns is
/// readable from where it was started — and its laws stay its own.
#[test]
fn a_sandbox_ritual_builds_a_universe_that_inherits_nothing_it_was_not_bonded() {
    let world = World::new("sandbox");
    let mut registry = world.primordial().registry().unwrap();
    let home = registry.create("here", "Here").unwrap();
    registry.activate(&home).unwrap();
    world.found("a1b2", "Ledger");
    law::decree(&home, &Law::new("house", "Be blunt.", &home.id)).unwrap();

    let landed = world
        .cast(
            &mut registry,
            &home,
            "a1b2",
            r#"((# pleroma/aeons) (kenoma "trial" "Try the new billing rules."))"#,
        )
        .expect("a sandbox lands");

    let registry = world.primordial().registry().unwrap();
    let trial = registry
        .resolve("trial")
        .expect("the sandbox universe exists");
    assert!(
        landed
            .rites
            .iter()
            .any(|rite| matches!(rite, Rite::Found { universe, .. } if universe == &trial.id)),
        "and a God was founded in it"
    );
    assert!(
        law::in_force(&registry, &trial).is_empty(),
        "a memory bond carries memory; the house law stays at home"
    );
    assert!(
        registry
            .bonds_from(&home.id)
            .iter()
            .any(|(to, flows)| to == &trial.id && flows.contains(&Flow::Memory)),
        "what the sandbox learns is readable from where it was started"
    );
}

/// A universe and a multiverse must never be given the same directory.
///
/// The primordial multiverse *is* `<store>/.universe`, so its universes' folders
/// and every other multiverse's folder are siblings: `<.universe>/books` and
/// `<.universe>/far-shore` differ only by what is inside them. A universe whose
/// slug lands on a multiverse therefore writes its own `registry.json`, laws and
/// chronicle *into that multiverse*, and dissolving it — which is
/// `remove_dir_all` on the universe's root — deletes the whole other world with
/// it. `Catalog::create` already refused to move a multiverse into a universe's
/// folder; this is the other direction, and the one that destroys work.
#[test]
fn a_universe_never_shares_a_directory_with_a_multiverse() {
    let world = World::new("sibling");
    let mut catalog = world.catalog();
    let far = catalog.create("Far Shore").unwrap();
    let mut here = world.primordial().registry().unwrap();

    // Naming a universe after a multiverse gives it a directory of its own,
    // rather than the multiverse's.
    let made = here.create("Far Shore", "Far Shore").unwrap();
    assert_ne!(made.id, "far-shore", "the colliding slug was moved on");
    assert_ne!(
        made.root, far.root,
        "the universe took the multiverse's folder"
    );
    assert!(
        far.root.join("registry.json").is_file(),
        "and the multiverse still has its own registry there"
    );

    // A folder that already holds a multiverse — written before this rule, or
    // by hand — is not the universe's to lose.
    let squatter = here.create("wilds", "Wilds").unwrap();
    std::fs::write(squatter.root.join("registry.json"), "{}")
        .expect("make the universe's folder look exactly like a multiverse");
    assert!(
        here.delete(&squatter).is_err(),
        "dissolving it would have taken a whole multiverse"
    );
    assert!(squatter.root.exists(), "refused, so nothing was removed");
    assert!(
        here.delete(&made).is_ok(),
        "an ordinary universe still goes, guard notwithstanding"
    );
}

/// `(dissolve where)` and `(raze where)` are different amounts of destruction,
/// and the difference is a God's whole workspace.
///
/// The first is what every ritual that does not say otherwise gets, including
/// one written before the option existed; the second is a word a person has to
/// choose, because nothing undoes it. Both refuse a God a window is holding.
#[test]
fn dissolving_a_universe_keeps_its_gods_and_raze_does_not() {
    let world = World::new("raze");
    let mut here = world.primordial().registry().unwrap();
    let books = here.create("books", "Books").unwrap();
    world.found("a1b2", "Ledger");
    world.found("c3d4", "Keeper");
    kaos_universe::place(&here, "a1b2", &books).unwrap();
    kaos_universe::place(&here, "c3d4", &books).unwrap();

    // The careful word, planned and applied through the framework.
    let landed = world
        .cast(
            &mut here,
            &books,
            "",
            r#"((# pleroma/aeons) (dissolve "books"))"#,
        )
        .expect("a universe dissolves");
    assert!(
        matches!(&landed.rites[0], Rite::Dissolve { gods, .. } if *gods == kaos_universe::Gods::Return),
        "the familiar verb is always the careful one"
    );
    assert!(world.store.join("a1b2").join("workspace.json").is_file());
    assert_eq!(
        here.home_of("a1b2").id,
        ORIGIN,
        "and it is homeless, not gone"
    );

    // The chosen word.
    let books = here.create("shelf", "Shelf").unwrap();
    kaos_universe::place(&here, "c3d4", &books).unwrap();
    let landed = world
        .cast(
            &mut here,
            &books,
            "",
            r#"((# pleroma/aeons) (raze "shelf"))"#,
        )
        .expect("a universe and its Gods are razed");
    assert!(
        matches!(&landed.rites[0], Rite::Dissolve { gods, .. } if *gods == kaos_universe::Gods::Unmake),
        "raze is a dissolve that means it"
    );
    assert!(!books.root.exists(), "the universe went");
    assert!(
        !world.store.join("c3d4").exists(),
        "and so did the God's workspace"
    );
    assert_eq!(
        here.placements().get("c3d4").map(String::as_str),
        None,
        "with no record left counting a God that is gone"
    );
    assert_eq!(
        here.placements().get("a1b2").map(String::as_str),
        Some(ORIGIN),
        "and the God that survived the first dissolve is still where it was put"
    );
    assert!(
        world.store.join("a1b2").join("workspace.json").is_file(),
        "a God that was not in it is untouched"
    );
}

/// Dissolving a multiverse with its Gods takes every workspace in it — and
/// refuses the whole thing rather than half of it when one is open.
#[test]
fn dissolving_a_multiverse_with_its_gods_takes_their_workspaces_and_refuses_a_locked_one() {
    let world = World::new("raze-mv");
    let mut catalog = world.catalog();
    let far = catalog.create("Far Shore").unwrap();
    let mut registry = far.registry().unwrap();
    let shore = registry.create("beach", "Beach").unwrap();
    world.found("a1b2", "Ledger");
    world.found("c3d4", "Keeper");
    kaos_universe::place(&registry, "a1b2", &shore).unwrap();
    registry.resolve(ORIGIN).unwrap().admit("c3d4").unwrap();

    let held = world.store.join("c3d4");
    let handle = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(held.join("workspace.lock"))
        .expect("a lock file");
    handle.lock().expect("hold the workspace");
    let refused = catalog.dissolve_with(&far, Gods::Unmake);
    assert!(refused.is_err(), "{refused:?}");
    assert!(far.root.exists(), "the multiverse is refused whole");
    assert!(
        world.store.join("a1b2").join("workspace.json").is_file(),
        "and nobody was taken while one was held"
    );
    drop(handle);

    assert_eq!(
        catalog.dissolve_with(&far, Gods::Unmake).unwrap().len(),
        2,
        "every God of every universe in it, including origin's"
    );
    assert!(!far.root.exists());
    assert!(!world.store.join("a1b2").exists());
    assert!(!world.store.join("c3d4").exists());
    assert!(
        world
            .primordial()
            .registry()
            .unwrap()
            .placements()
            .is_empty(),
        "and the multiverse that stayed does not claim them either"
    );
}

/// A God deleted from the shell must stop being counted everywhere.
///
/// Membership lives in a universe's `members.json`, not in the God's own
/// directory, so removing the workspace leaves the record behind: `ls` and
/// `multiverses` keep counting a God that no longer exists, and `home_of`
/// answers with a universe holding nothing.
#[test]
fn unmaking_a_god_from_the_shell_takes_its_placement_with_it() {
    let world = World::new("unplace");
    let mut here = world.primordial().registry().unwrap();
    let books = here.create("books", "Books").unwrap();
    world.found("a1b2", "Ledger");
    kaos_universe::place(&here, "a1b2", &books).unwrap();
    assert_eq!(here.home_of("a1b2").id, "books");

    // The shell's `god rm … --force` goes through the same delivery every
    // caster uses, and unmakes the workspace there rather than queueing a rite
    // no host would ever carry out.
    let cosmos = kaos_universe::cosmos::Cosmos::read_in(&world.store, &here);
    let mut host = kaos_universe::delivery::Queue {
        cosmos: &cosmos,
        universe: books.clone(),
    };
    let casting = kaos_universe::Casting {
        source: String::new(),
        universe: books.id.clone(),
        god: String::new(),
        by: "test".into(),
        at: kaos_universe::stamp(),
        rites: vec![Rite::Unmake { god: "a1b2".into() }],
        steps: Vec::new(),
    };
    let outcome = kaos_universe::delivery::apply(&mut here, &casting, &mut host);
    assert!(outcome.ok(), "{:?}", outcome.failed);
    assert_eq!(outcome.applied.len(), 1, "it happened, not queued");
    assert!(!world.store.join("a1b2").exists(), "the workspace is gone");

    let here = world.primordial().registry().unwrap();
    assert!(
        !here.placements().contains_key("a1b2"),
        "and nothing claims it any more"
    );
    assert!(books.members().is_empty(), "the universe let go of it");
}
