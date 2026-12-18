//! The documented costs, checked against what actually fires.
//!
//! Cost readability is the language's central claim — one written prompt is one
//! firing, and a program's price can be counted by reading it. Every macro in
//! the standard library states its own cost in a `; Cost:` line, and until this
//! file existed **nothing verified a single one of them**.
//!
//! That gap was not theoretical. Five macros in `source/self` documented one
//! call and cost forty-seven, because they put `<>` in a position that runs the
//! whole program rather than one that reads it. They were found by a sweep that
//! ran the library, not by a check that read it — and a check that reads it is
//! cheaper and catches the class.
//!
//! # What is checked, and what is not
//!
//! `Cost: nothing` is exact and binary, so it is checked exhaustively. The
//! remaining phrasings are prose describing conditional costs — "plus the
//! mediation if the judge is a prompt", "whatever `work` costs" — and cannot be
//! machine-read without inventing a notation and retrofitting it across the
//! whole library. Inventing one to make a test pass would be the wrong way
//! round; the prose is for a reader, and it earns its place.
//!
//! The inverse check — that a macro documenting firings makes them — was built
//! and then removed. It cannot be made sound: a macro's cost usually comes from
//! the work it is HANDED, and the harness has to invent that argument. Nothing
//! in the source says whether a `worker` takes none, one or three parameters,
//! so a generic placeholder fails arity and the macro fires nothing — reported
//! as a broken macro when the harness is what is broken. Four false failures
//! out of five, and no way to tell them from a real one.
//!
//! A test that is right four times in five is worse than no test, because the
//! failures teach people to ignore it. If that check is wanted, the library
//! needs to state its argument shapes in a form a machine can read, and that is
//! a change to 175 macros rather than a change to this file.
//!
//! So this covers the strongest claim rather than every claim: **a macro that
//! says it is free must be free.** Those are the macros a program leans on to
//! decide things without paying — every gate, every measure, the whole numeric
//! plane — and they are exactly the ones where a silent cost would be missed.
//!
//! # Free means free when RUN
//!
//! Each macro is executed, and a free one must fire nothing.
//!
//! The first version of this file read each macro in interpolation position
//! instead, reasoning that it isolated the macro's own cost. It did — by
//! suppressing every firing, so nothing could ever fail. Injecting a macro that
//! obviously fires and watching the check pass is how that was found, and it is
//! why the check is now verified against a deliberate defect rather than only
//! against a clean tree.
//!
//! Running strictly also caught three macros whose documentation was imprecise.
//! `std-next` is `'($ a b)`: the assembly is free, and then the assembled text
//! is a prompt in execution position, so it fires once. `Cost: nothing` said
//! the first half and omitted the second. They now state both.

mod support;

use rebis_lang::{orchestrate, parse, std_modules, Record};
use support::{empty_record, ScriptedOracle};

/// One macro definition and the cost documented above it.
struct Documented {
    name: String,
    arity: usize,
    cost: String,
}

/// Every top-level `(~ name (params…)` in a module, paired with the nearest
/// `; Cost:` line above it.
///
/// Walks backward from the definition through the comment block and stops at
/// the first line that is neither a comment nor blank, so a macro cannot
/// accidentally inherit the cost of the one before it.
/// Which lines of `source` belong to a `(_ ...)` type declaration.
///
/// A declaration sits between a macro's doc comment and its definition, so
/// the upward scan for `; Cost:` has to walk past one exactly as it walks
/// past a comment — a declaration is part of what documents a macro, not a
/// separator between one macro and the next. Declarations span several
/// lines often enough (a nested signature does not fit on one) that
/// matching a line prefix is not enough; this tracks paren depth forward,
/// ignoring parens inside quoted text.
fn declaration_lines(source: &str) -> std::collections::BTreeSet<usize> {
    let mut inside = std::collections::BTreeSet::new();
    let mut depth = 0usize;
    let mut in_string = false;
    for (index, line) in source.lines().enumerate() {
        if depth == 0 && !line.trim_start().starts_with("(_ ") {
            continue;
        }
        inside.insert(index);
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' if in_string => {
                    chars.next();
                }
                '"' => in_string = !in_string,
                ';' if !in_string => break,
                '(' if !in_string => depth += 1,
                ')' if !in_string => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if depth == 0 {
            in_string = false;
        }
    }
    inside
}

fn documented(source: &str) -> Vec<Documented> {
    let lines: Vec<&str> = source.lines().collect();
    let declarations = declaration_lines(source);
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("(~ ") {
            continue;
        }
        let after = &trimmed[3..];
        let name: String = after.chars().take_while(|c| !c.is_whitespace()).collect();
        let rest = &after[name.len()..];
        let (Some(open), Some(close)) = (rest.find('('), rest.find(')')) else {
            continue;
        };
        if close < open {
            continue;
        }
        let arity = rest[open + 1..close].split_whitespace().count();

        let mut cost = String::new();
        for earlier in (0..index).rev() {
            if declarations.contains(&earlier) {
                continue;
            }
            let above = lines[earlier].trim_start();
            if let Some(stated) = above.strip_prefix("; Cost:") {
                cost = stated.trim().to_string();
                break;
            }
            if !above.starts_with(';') && !above.is_empty() {
                break;
            }
        }
        found.push(Documented { name, arity, cost });
    }
    found
}

/// How many firings a macro makes, RUN.
///
/// Run, not interpolated. An earlier version of this file read each macro as a
/// `$` operand, reasoning that this isolated the macro's own cost — and it did,
/// by suppressing every firing there is. The check passed a deliberately broken
/// macro, which is how it was caught. A test that cannot fail is worse than no
/// test; it is a green light wired to nothing.
///
/// Arguments are non-firing placeholders — real zero-argument macros whose body
/// is a numeric block — so a macro that CALLS its argument gets something
/// callable, and any firing counted here is the macro's own.
fn firings_added(module: &str, macro_name: &str, arity: usize) -> Option<usize> {
    let mut placeholders = String::new();
    let mut arguments = String::new();
    for i in 0..arity {
        use std::fmt::Write;
        let _ = write!(placeholders, "(~ arg{i} () |0|) ");
        let _ = write!(arguments, " arg{i}");
    }
    let program = format!("((# {module}) {placeholders}({macro_name}{arguments}))");

    let tree = parse(&program).ok()?;
    let answers: Vec<Option<&str>> = (0..40).map(|_| Some("answered")).collect();
    let oracle = ScriptedOracle::answers(&answers);
    let mut record: Record = empty_record();
    let _ = orchestrate(&tree, &mut record, &oracle);
    Some(oracle.prompts().len())
}

/// **A macro that says it is free must be free.**
///
/// The strongest claim the library makes, checked against every macro that
/// makes it.
#[test]
fn every_macro_documented_as_free_fires_nothing() {
    let mut checked = 0;
    let mut violations = Vec::new();
    for (module, source) in std_modules() {
        for entry in documented(source) {
            if !entry.cost.starts_with("nothing") {
                continue;
            }
            checked += 1;
            match firings_added(module, &entry.name, entry.arity) {
                None => violations.push(format!(
                    "{module} :: {} does not parse when called",
                    entry.name
                )),
                Some(0) => {}
                Some(extra) => violations.push(format!(
                    "{module} :: {} documents `Cost: nothing` but adds {extra} firing(s)",
                    entry.name
                )),
            }
        }
    }
    assert!(
        checked >= 40,
        "only {checked} free macros found — the scan is broken, not the library"
    );
    assert!(violations.is_empty(), "{violations:#?}");
}

/// A macro cannot ship without stating what it costs.
///
/// The check above is only worth having if the field it reads is always there;
/// a macro with no `Cost:` line would pass every test in this file by being
/// invisible to it.
#[test]
fn every_macro_states_its_cost() {
    let mut missing = Vec::new();
    let mut total = 0;
    for (module, source) in std_modules() {
        for entry in documented(source) {
            total += 1;
            if entry.cost.is_empty() {
                missing.push(format!("{module} :: {}", entry.name));
            }
        }
    }
    assert!(
        total >= 170,
        "only {total} macros found — the scan is broken"
    );
    assert!(
        missing.is_empty(),
        "macros with no documented cost: {missing:#?}"
    );
}

/// `nothing` must be spelled `nothing`.
///
/// The free check keys on that exact word, so a macro documented as `free` or
/// `none` or `zero` would be skipped silently — passing by not being looked at,
/// which is the failure mode a test suite is least likely to notice.
#[test]
fn a_free_macro_cannot_spell_it_some_other_way() {
    let mut wrong = Vec::new();
    for (module, source) in std_modules() {
        for entry in documented(source) {
            let lowered = entry.cost.to_lowercase();
            let claims_free = lowered.starts_with("free")
                || lowered.starts_with("none")
                || lowered.starts_with("zero")
                || lowered.starts_with("no calls");
            if claims_free {
                wrong.push(format!(
                    "{module} :: {} says {:?} — write `nothing`, which is the word the check reads",
                    entry.name, entry.cost
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The floor must never exceed what a program can actually fire.
///
/// This is the enrichment's one promise: a declared budget is refused
/// only when the program's own structure ALREADY guarantees more, so a
/// refusal can never be a false alarm. That promise was breakable. Rebis
/// expands a macro by substituting its parameters, so an argument whose
/// parameter the body never mentions is not evaluated lazily — it is
/// never inserted at all and disappears with the expansion. The floor
/// charged for it anyway, and `(ignore ($ "a" "b"))` priced at two
/// firings a program that fires one.
///
/// Checked differentially, against the evaluator rather than against
/// another reading of the source: run the program, count the prompts,
/// and require the floor to be no larger. A cost test that only compares
/// the checker with itself cannot catch this class at all.
#[test]
fn the_floor_never_exceeds_what_actually_fires() {
    let cases = [
        // The parameter is never mentioned, so the argument never runs.
        (r#"((~ ignore (x) "fixed") (ignore ($ "a" "b")))"#, 1),
        // Mentioned — and STILL one firing, because `$` interpolates its
        // operands into a single prompt rather than running them. Where
        // the parameter sits decides the price, not the argument.
        (r#"((~ use (x) ($ "wrap" x)) (use ($ "a" "b")))"#, 1),
        // Two arguments, one dropped and one interpolated: still one.
        (
            r#"((~ half (a b) ($ "keep" a)) (half ($ "one" "two") ($ "three" "four")))"#,
            1,
        ),
        // The same argument in a position that DOES run it.
        (r#"((~ stage (x) (-> "first" x)) (stage ($ "a" "b")))"#, 2),
        // A coproduct runs exactly one branch; the floor takes the min.
        (
            r#"((~ pick (c y n) (% c y n)) (pick "gate" "yes" ($ "a" "b")))"#,
            2,
        ),
    ];
    for (source, expected_fires) in cases {
        let program = parse(source).expect("parse");
        let floor = rebis_lang::solve(&program).program_cost.fires as usize;
        let oracle = ScriptedOracle::answers(&[
            Some("1"),
            Some("1"),
            Some("1"),
            Some("1"),
            Some("1"),
            Some("1"),
        ]);
        let mut record: Record = empty_record();
        let run = orchestrate(&program, &mut record, &oracle);
        assert!(
            run.diagnostics.is_empty(),
            "{source}: {:?}",
            run.diagnostics
        );
        let actual = oracle.prompts().len();
        assert_eq!(actual, expected_fires, "{source} fired {actual}");
        assert!(
            floor <= actual,
            "{source}: floor {floor} exceeds the {actual} it can actually fire — a floor \
             that over-counts makes a budget refusal a false alarm"
        );
    }
}
