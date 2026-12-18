mod support;
use support::World;

#[test]
fn repro_loom() {
    let world = World::new("repro");
    world.found("a1b2", "Planner");
    let registry = kaos_universe::universes::Registry::open_in(&world.universe_dir()).unwrap();
    let universe = registry.active();
    let one = r#"((# pleroma/aeons)
  (enthrone "Loom" "weave")
  (in-archon "Loom" (
    (emanate "Cataloguer" "catalogue")
    (emanate "Redesigner" "redesign")
    (yoke "Cataloguer" "Redesigner"))))"#;
    let casting = world.plan(&registry, &universe, "a1b2", one);
    println!(
        "one: {:?}",
        casting
            .map(|c| format!("{:?}", c.rites))
            .map_err(|e| e.chars().take(300).collect::<String>())
    );
}
