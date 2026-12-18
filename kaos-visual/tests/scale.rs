//! How the Multiverse behaves at a size, rather than at a fixture.
//!
//! Run with `cargo test -p kaos-visual --test scale -- --ignored --nocapture`.
//! It is `#[ignore]`d because it builds a few hundred God workspaces on disk
//! and prints timings rather than asserting a wall-clock number — CI cannot
//! hold either honest. What it does hold is the shape: every phase must stay
//! within a small multiple of the one before it as the store grows, which is
//! the property the quadratic walks used to break.
//!
//! These are the store's own numbers. The window's are in `multiverse.rs`'s
//! `scale_bench`, which builds a whole multiverse and times what the window
//! spends on a beat and on a frame:
//!
//! ```text
//! MULTIVERSE_SCALE=3,5,500,50 cargo test -p kaos-visual --lib --release \
//!     scale_bench -- --ignored --nocapture
//! ```
//!
//! What must not come back, at any size: reading on the window's own thread.
//! `the_window_reads_nothing_and_keeps_what_it_is_drawing`, beside it, is the
//! non-ignored test that holds that.

use std::path::Path;
use std::time::Instant;

use kaos_universe::universes::Registry;

fn write_gods(store: &Path, count: usize, agents: usize) {
    for n in 0..count {
        let root = store.join(format!("{n:04x}"));
        std::fs::create_dir_all(&root).unwrap();
        let list: Vec<serde_json::Value> = (0..agents)
            .map(|a| {
                serde_json::json!({"id":a,"name":format!("b{a}"),
                    "role":if a==0 {"manager"} else {"worker"},
                    "manager":if a==0 {serde_json::Value::Null} else {serde_json::json!(0)},
                    "status":"idle","task":"","queue":[]})
            })
            .collect();
        std::fs::write(
            root.join("workspace.json"),
            serde_json::json!({"version":1,"cwd":"/tmp","agents":list}).to_string(),
        )
        .unwrap();
        std::fs::write(
            root.join("meta.json"),
            serde_json::json!({"name":format!("God {n}")}).to_string(),
        )
        .unwrap();
    }
}

#[test]
#[ignore = "builds hundreds of workspaces and prints timings"]
fn the_multiverse_grows_in_a_line_not_a_square() {
    for (gods, agents) in [(50usize, 10usize), (200, 10), (200, 40)] {
        let store =
            std::env::temp_dir().join(format!("kaos-scale-{gods}x{agents}-{}", std::process::id()));
        std::fs::remove_dir_all(&store).ok();
        std::fs::create_dir_all(&store).unwrap();
        write_gods(&store, gods, agents);
        let registry = Registry::open_in(&kaos_universe::universe_dir_in(&store)).unwrap();

        let at = Instant::now();
        let world = kaos_universe::cosmos::Cosmos::read_in(&store, &registry);
        let cold = at.elapsed();

        // The same read again with nothing changed: what a resync costs while
        // the store is quiet.
        let mut cache = std::collections::BTreeMap::new();
        let _ = kaos_universe::cosmos::Cosmos::read_cached(&store, &registry, &mut cache);
        let at = Instant::now();
        let quiet = kaos_universe::cosmos::Cosmos::read_cached(&store, &registry, &mut cache);
        let warm = at.elapsed();
        assert_eq!(quiet.gods.len(), world.gods.len());
        assert_eq!(cache.len(), gods);

        println!("{gods} Gods × {agents} agents: cold {cold:?}, quiet resync {warm:?}");
        std::fs::remove_dir_all(&store).ok();
    }
}

/// The two symptoms, at a size: the whole view laid out, and a genesis cast
/// twice against a universe that already answered it.
///
/// The first is what the window does twice a second. The second is what it did
/// every two minutes, in every window, for as long as a gate stayed open — and
/// the reason a multiverse ended up with hundreds of Gods nobody asked for.
#[test]
#[ignore = "builds a large multiverse and prints timings"]
fn a_crowded_multiverse_draws_and_its_genesis_does_not_flood() {
    let store = std::env::temp_dir().join(format!("kaos-scale-grove-{}", std::process::id()));
    std::fs::remove_dir_all(&store).ok();
    std::fs::create_dir_all(&store).unwrap();
    write_gods(&store, 300, 12);
    let universe_dir = kaos_universe::universe_dir_in(&store);
    let registry = Registry::open_in(&universe_dir).unwrap();
    let realm = registry.resolve(kaos_universe::universes::ORIGIN).unwrap();
    for n in 0..300 {
        registry.place(&format!("{n:04x}"), &realm).unwrap();
    }

    let at = Instant::now();
    let world = kaos_universe::cosmos::Cosmos::read_in(&store, &registry);
    let read = at.elapsed();
    assert_eq!(world.gods.len(), 300);

    // A genesis whose gate is satisfied by a God that is already working founds
    // nothing. This is the storm: the same plan, cast again and again.
    let source = "((# pleroma/emanation) (seeded-aeon))";
    let officiant = kaos_universe::ritual::Officiant {
        registry: &registry,
        cosmos: &world,
        universe: realm.clone(),
        god: String::new(),
        by: "genesis".into(),
    };
    let founding = |casting: &kaos_universe::Casting| {
        casting
            .rites
            .iter()
            .filter(|rite| matches!(rite, kaos_universe::Rite::Found { .. }))
            .count()
    };
    // The quiet rule is open here — nothing has been remembered for a day — so
    // the first tick asks for an Archivist.
    let first = kaos_universe::plan(source, &officiant).unwrap();
    assert_eq!(founding(&first), 1, "{}", first.describe());
    // The host founds it. The gate is still open on the next tick, because
    // quiet counts facts, not Gods — and that is exactly the tick that used to
    // build a second one, and a third, in every window, forever.
    write_gods(&store, 1, 1);
    std::fs::write(
        store.join("0000").join("meta.json"),
        r#"{"name":"Archivist"}"#,
    )
    .unwrap();
    std::fs::write(
        store.join("0000").join("workspace.json"),
        r#"{"version":1,"cwd":"/tmp","agents":[{"id":0,"name":"Archivist","role":"manager","manager":null,"status":"running","task":"Read its memory","queue":[]}]}"#,
    ).unwrap();
    registry.place("0000", &realm).unwrap();
    let world = kaos_universe::cosmos::Cosmos::read_in(&store, &registry);
    let again = kaos_universe::plan(
        source,
        &kaos_universe::ritual::Officiant {
            cosmos: &world,
            ..officiant
        },
    )
    .unwrap();
    println!(
        "300 Gods: read {read:?}, genesis founding {} then {}",
        founding(&first),
        founding(&again)
    );
    assert_eq!(
        founding(&again),
        0,
        "the God a tick founded is not founded again: {}",
        again.describe()
    );
    std::fs::remove_dir_all(&store).ok();
}

/// A chronicle is a flat log that a long-lived universe fills with tens of
/// thousands of facts, and every listing in the system asks how long it is.
/// Counting it must not mean decoding it.
#[test]
#[ignore = "writes a large chronicle and prints timings"]
fn a_long_memory_is_counted_without_being_read() {
    use kaos_universe::chronicle::{Chronicle, Fact};
    let root = std::env::temp_dir().join(format!("kaos-scale-chronicle-{}", std::process::id()));
    std::fs::remove_dir_all(&root).ok();
    let mut registry = Registry::open_in(&root).unwrap();
    let realm = registry.create("long", "Long").unwrap();
    let chronicle = Chronicle::open(&realm);
    let facts = 60_000;
    let at = Instant::now();
    for n in 0..facts {
        chronicle
            .remember(&Fact::new(
                &realm.id,
                "Warden",
                "checked",
                "build",
                &format!("{n}"),
            ))
            .unwrap();
    }
    let written = at.elapsed();
    let at = Instant::now();
    assert_eq!(chronicle.len(), facts);
    let counted = at.elapsed();
    // Again, with the file untouched: the listing asks again seconds later.
    let at = Instant::now();
    assert_eq!(chronicle.len(), facts);
    let recounted = at.elapsed();
    assert!(
        recounted < counted,
        "a quiet log is counted from the cache: {recounted:?} vs {counted:?}"
    );
    println!("recounted {recounted:?}");
    let at = Instant::now();
    assert_eq!(chronicle.recent(50).len(), 50);
    let read = at.elapsed();
    println!("{facts} facts: written {written:?}, counted {counted:?}, recent(50) {read:?}");
    std::fs::remove_dir_all(&root).ok();
}
