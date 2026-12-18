//! Every shipped example parses, and runs without disagreeing with itself.
//!
//! Nothing checked these, and `examples/orbital-observatory.rebis` had not
//! parsed since the `&` form changed under it — a committed, documented example
//! that could not run, found only by sweeping the directory by hand.
//!
//! The bar here is deliberately structural rather than semantic. A scripted
//! oracle says the same thing to every prompt, so what an example ANSWERS under
//! test means nothing; what it must not do is call a name that does not exist,
//! call one at the wrong arity, or nest until the runtime stops it. Those three
//! are the language disagreeing with the example, and they are exactly what
//! nobody notices until the file is run.

mod support;

use rebis_lang::{orchestrate, parse, Record};
use support::{empty_record, ScriptedOracle};

/// Every `.rebis` under `examples/`, so a new one is covered by existing.
fn examples() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut found: Vec<(String, String)> = std::fs::read_dir(dir)
        .expect("examples directory")
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "rebis"))
        .map(|entry| {
            (
                entry
                    .path()
                    .file_stem()
                    .expect("stem")
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read_to_string(entry.path()).expect("read"),
            )
        })
        .collect();
    found.sort();
    found
}

#[test]
fn every_example_parses() {
    let found = examples();
    assert!(found.len() >= 8, "only {} examples found", found.len());
    for (name, source) in &found {
        if let Err(error) = parse(source) {
            panic!("examples/{name}.rebis does not parse: {error}");
        }
    }
}

#[test]
fn every_example_prints_and_reparses() {
    for (name, source) in &examples() {
        let parsed = parse(source).expect("parse");
        let printed = rebis_lang::format(&parsed);
        let again = parse(&printed)
            .unwrap_or_else(|error| panic!("examples/{name}.rebis did not reparse: {error}"));
        assert_eq!(again, parsed, "the formatter changed examples/{name}.rebis");
    }
}

/// Whether an example RUNS is checked in kaos, not here.
///
/// Several import collection modules — `git/workflow`, `conserve/law` — and the
/// collection is vendored by kaos, not by the language. A resolver reaching
/// across into a sibling checkout is exactly the coupling the module system
/// exists to avoid, so the run-level sweep lives in
/// `kaos-core/tests/library_runs.rs`, which already has the whole library in
/// hand. What belongs here is syntax, which needs nothing but the parser.
#[test]
#[ignore = "needs the collection; kaos-core/tests/library_runs.rs covers it"]
fn no_example_calls_a_name_that_does_not_exist() {
    for (name, source) in &examples() {
        let answers: Vec<Option<&str>> = (0..400).map(|_| Some("a plausible finding")).collect();
        let oracle = ScriptedOracle::answers(&answers);
        let mut record: Record = empty_record();
        let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);

        let wrong: Vec<String> = run
            .diagnostics
            .iter()
            .map(std::string::ToString::to_string)
            .filter(|text| {
                text.contains("undefined")
                    || text.contains("expected")
                    // A form that re-enters itself until the runtime stops it.
                    // `source/self` shipped five of these, each documenting one
                    // call and costing forty-seven.
                    || text.contains("nesting")
            })
            .collect();
        assert!(wrong.is_empty(), "examples/{name}.rebis: {wrong:#?}");
    }
}
