//! `i` — the quarter turn, in the numeric plane.
//!
//! Not the imaginary *space* — that is `{ }`, a modality of memory, and it has
//! nothing to do with this. This is the other sense of the word: `^` negates,
//! and negating twice is the original, so `^` is a half turn of the plane. Ask
//! what a quarter turn is and no ratio answers, so the plane holds one more
//! kind of quantity, `2+3i`, and every operator above extends to it in the one
//! way that keeps its laws.
//!
//! Two claims are worth more than the arithmetic and most of the file is about
//! them. First, **the turn costs nothing**: it lives entirely inside `| |`, so
//! every test here runs with no model available at all. Second, **nothing that
//! did not have a turn behaves differently** — a flat quantity prints as it
//! always printed, and what the turn does not extend to refuses rather than
//! inventing an answer.

mod support;

use rebis_lang::{orchestrate, parse, RuntimeDiagnostic};
use support::{empty_record, ScriptedOracle};

/// Run a program with no model available at all — anything that fires would
/// fail, so a passing test proves the turn is free.
fn quantity(source: &str) -> Option<String> {
    let oracle = ScriptedOracle::answers(&[]);
    let mut record = empty_record();
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(
        oracle.prompts().is_empty(),
        "the numeric plane fired a model: {:?}",
        oracle.prompts()
    );
    run.output
}

/// What a program said it could not do. `[abs]` of `1+i` has no exact answer
/// and the plane says so; a test that only checked the answer was `None` would
/// pass just as well if the form had been silently dropped.
fn refusal(source: &str) -> String {
    let oracle = ScriptedOracle::answers(&[]);
    let mut record = empty_record();
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    let messages: Vec<String> = run
        .diagnostics
        .iter()
        .filter_map(|diagnostic| match diagnostic {
            RuntimeDiagnostic::Quantity { message } => Some(message.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        messages.len(),
        1,
        "expected one refusal, got {:?} (all: {:?})",
        messages,
        run.diagnostics
    );
    messages.into_iter().next().unwrap()
}

#[test]
fn the_unit_is_a_numeral_like_any_other() {
    // The plane's rule for a bare word is unchanged: a token that reads as a
    // number IS one. `i` now reads as one, so it needed no new syntax — and a
    // coefficient is `[product]`, because multiplication was already here.
    assert_eq!(quantity("|i|").as_deref(), Some("i"));
    assert_eq!(quantity("|([product] 3 i)|").as_deref(), Some("3i"));
    assert_eq!(quantity("|($ 2 ([product] 3 i))|").as_deref(), Some("2+3i"));
    // `^` reaches both parts, being a half turn.
    assert_eq!(
        quantity("|(^ ($ 2 ([product] 3 i)))|").as_deref(),
        Some("-2-3i")
    );
    assert_eq!(
        quantity("|($ 2 (^ ([product] 3 i)))|").as_deref(),
        Some("2-3i")
    );
}

#[test]
fn the_quarter_turn_squares_to_the_half_turn() {
    // The reason it exists. `^` is an involution, so it is a half turn; this is
    // the thing whose square is that, and the plane had no such thing before.
    assert_eq!(quantity("|([product] i i)|").as_deref(), Some("-1"));
    assert_eq!(quantity("|([product] i i i i)|").as_deref(), Some("1"));
    // So it is a fourth root of one, and three turns is the way back by one.
    assert_eq!(quantity("|([product] i i i)|").as_deref(), Some("-i"));
}

#[test]
fn multiplication_crosses_the_parts_over() {
    // (2+3i)(4+5i) = -7+22i. The one operation the turn genuinely changes.
    let source = "|([product] ($ 2 ([product] 3 i)) ($ 4 ([product] 5 i)))|";
    assert_eq!(quantity(source).as_deref(), Some("-7+22i"));
    // A sum is part by part, which needs nothing said about it.
    assert_eq!(
        quantity("|([sum] ($ 2 ([product] 3 i)) ($ 4 ([product] 5 i)))|").as_deref(),
        Some("6+8i")
    );
}

#[test]
fn a_turned_part_that_cancels_leaves_an_ordinary_quantity() {
    // The invariant that keeps the turn from spreading: it is visible only when
    // there is one. A quantity plus its conjugate prints as a number, not as a
    // number with an apologetic `+0i` after it.
    let z = "($ 2 ([product] 3 i))";
    assert_eq!(
        quantity(&format!("|([sum] {z} ([conjugate] {z}))|")).as_deref(),
        Some("4")
    );
    assert_eq!(quantity("|([sum] i (^ i))|").as_deref(), Some("0"));
    assert_eq!(quantity("|([product] 0 i)|").as_deref(), Some("0"));
}

#[test]
fn the_readings_a_turn_needs_that_a_fold_cannot_give() {
    let z = "($ 2 ([product] 3 i))";
    assert_eq!(quantity(&format!("|([flat] {z})|")).as_deref(), Some("2"));
    // How far it is turned, as a flat quantity — the coefficient, not the part.
    // That is what lets everything downstream keep working on what comes out.
    assert_eq!(quantity(&format!("|([turned] {z})|")).as_deref(), Some("3"));
    assert_eq!(
        quantity(&format!("|([less] ([turned] {z}) 4)|")).as_deref(),
        Some("1")
    );
    assert_eq!(
        quantity(&format!("|([conjugate] {z})|")).as_deref(),
        Some("2-3i")
    );
    // And the conjugate is an involution, like `^` and like `[reciprocal]`.
    assert_eq!(
        quantity(&format!("|([conjugate] ([conjugate] {z}))|")).as_deref(),
        Some("2+3i")
    );
}

#[test]
fn dividing_by_a_turned_quantity_stays_exact() {
    // Through the conjugate, so the denominator becomes flat and both parts are
    // an ordinary rational division. Nothing is approximated, which is the same
    // promise the plane makes about a third.
    assert_eq!(
        quantity("|([reciprocal] ($ 1 i))|").as_deref(),
        Some("1/2-1/2i")
    );
    assert_eq!(quantity("|([reciprocal] i)|").as_deref(), Some("-i"));
    assert_eq!(
        quantity("|([product] ($ 1 i) ([reciprocal] ($ 1 i)))|").as_deref(),
        Some("1")
    );
    // Division by a turned quantity, spelled the way the library spells it.
    assert_eq!(
        quantity("|([product] ($ 3 i) ([reciprocal] ($ 1 i)))|").as_deref(),
        Some("2-i")
    );
}

#[test]
fn a_magnitude_is_exact_or_it_is_refused() {
    // The Pythagorean pairs land exactly.
    assert_eq!(
        quantity("|([abs] ($ 3 ([product] 4 i)))|").as_deref(),
        Some("5")
    );
    // The ordinary case is irrational, and the plane will not round at a
    // precision nobody chose — the same rule `[round]` follows, where the grid
    // is always asked for. The diagnostic names the size that IS exact.
    let message = refusal("|([abs] ($ 1 i))|");
    assert!(message.contains("[norm]"), "{message}");
    assert_eq!(quantity("|([norm] ($ 1 i))|").as_deref(), Some("2"));
    // A norm is a quantity times its own conjugate, and always flat.
    assert_eq!(
        quantity("|([norm] ($ 3 ([product] 4 i)))|").as_deref(),
        Some("25")
    );
    // A flat quantity's magnitude is what it always was.
    assert_eq!(quantity("|([abs] ($ 3 (^ 10)))|").as_deref(), Some("7"));
}

#[test]
fn what_has_no_order_says_so_instead_of_answering() {
    // There is no arrangement of the turned quantities that multiplication
    // respects. A comparison that quietly answered `0` would be a wrong answer
    // in the shape of a right one — and `%` reads `0`, so it would have gone on
    // to take a branch on it.
    for source in [
        "|([less] i 1)|",
        "|([more] i 1)|",
        "|([max] 1 i)|",
        "|([min] i 2)|",
    ] {
        let message = refusal(source);
        assert!(message.contains("order"), "{source}: {message}");
    }
    // Equality is structural and needs no line to sit on, so it still reads.
    assert_eq!(quantity("|([same] i i)|").as_deref(), Some("1"));
    assert_eq!(quantity("|([same] i 1)|").as_deref(), Some("0"));
    assert_eq!(
        quantity("|([same] ([product] i i) (^ 1))|").as_deref(),
        Some("1")
    );
}

#[test]
fn a_regime_wants_a_line_too() {
    // `/` interprets under a regime, and a remainder needs a sign to carry.
    let message = refusal("|(/ 9 ([product] 3 i))|");
    assert!(message.contains("flat"), "{message}");
    let message = refusal("|(/ i 38)|");
    assert!(message.contains("flat"), "{message}");
}

#[test]
fn both_parts_step_back_onto_a_coarse_grid() {
    // An iteration over turned quantities grows the turned denominator exactly
    // as fast as the flat one, so `[round]` moves both.
    let ugly = "($ ([product] 76293945313 ([reciprocal] 25431315104)) \
                   ([product] i 76293945313 ([reciprocal] 25431315104)))";
    assert_eq!(
        quantity(&format!("|([round] {ugly} 100)|")).as_deref(),
        Some("3+3i")
    );
    // And the grid is a flat count of denominators, not a turn.
    let message = refusal("|([round] 1/3 i)|");
    assert!(message.contains("whole number"), "{message}");
}

#[test]
fn the_gate_reads_a_turned_quantity_as_something_rather_than_nothing() {
    // `%` branches on zero or not-zero. A turned quantity is not zero, so it
    // takes the first branch — no new rule, and no silent sign test either.
    assert_eq!(quantity("|(% i 1 0)|").as_deref(), Some("1"));
    assert_eq!(quantity("|(% ([sum] i (^ i)) 1 0)|").as_deref(), Some("0"));
}

#[test]
fn a_turned_quantity_crosses_out_and_back_in() {
    // What makes the planes compose. A quantity crossing out is its written
    // form and a numeral crossing back in reads as itself — so a value bound in
    // one plane is usable in the other, and the two-part form is no exception.
    // A binding stores what the quantity printed as, so if `2+3i` did not read
    // back this is where the turn would quietly stop being a quantity.
    assert_eq!(
        quantity("(= z |($ 2 ([product] 3 i))| |([norm] z)|)").as_deref(),
        Some("13")
    );
    assert_eq!(
        quantity("(= z |([reciprocal] ($ 1 i))| |([conjugate] z)|)").as_deref(),
        Some("1/2+1/2i")
    );
    // Naming one inside the plane, where the same round trip happens through a
    // port rather than through the text plane.
    assert_eq!(
        quantity("|(= z ($ 1 i) ([product] z z))|").as_deref(),
        Some("2i")
    );
}

#[test]
fn a_program_that_binds_i_still_owns_the_name() {
    // The unit is a numeral, and a bound name is looked up before a numeral is
    // read — so a program with its own `i` is unaffected. This is the whole
    // safety argument for spelling the unit with the letter everyone spells it
    // with, and it is worth a test because the alternative is a language that
    // silently broke every loop counter called `i`.
    assert_eq!(quantity("|(= i 7 ($ i i))|").as_deref(), Some("14"));
    // Including as a macro parameter, where the name is substituted before the
    // plane ever reads it — `i` is the most-used parameter name there is.
    assert_eq!(
        quantity("((~ twice (i) '($ ,i ,i)) |(twice 5)|)").as_deref(),
        Some("10")
    );
    // And where it is not bound, it is the turn.
    assert_eq!(quantity("|(= n 7 ([product] n i))|").as_deref(), Some("7i"));
}

#[test]
fn a_word_that_merely_ends_in_the_unit_is_still_a_word() {
    // A numeral is read by parsing the coefficient, not by looking at the last
    // letter. If it were the letter, every library name ending in `i` would
    // become a quantity — and the failure would surface somewhere else, as a
    // name bound to nothing.
    let message = refusal("|pi|");
    assert!(
        message.contains("neither a quantity nor a name"),
        "{message}"
    );
}

/// The crossing back: a turned quantity written into the text it decided.
///
/// The mediators carry text into the plane and this is the only way out, so
/// without it a program could compute a turn and then have no way to say what
/// it was. The interpolation itself fires nothing; the `$` around it is what
/// costs the one call.
#[test]
fn a_turned_quantity_can_be_written_into_the_text_it_decided() {
    let oracle = ScriptedOracle::answers(&[Some("noted")]);
    let mut record = empty_record();
    let source = r#"($ "the root is " |([reciprocal] i)| " here")"#;
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert_eq!(run.output.as_deref(), Some("noted"));
    assert_eq!(
        oracle.prompts().first().map(String::as_str),
        Some("the root is -i here"),
        "{:?}",
        oracle.prompts()
    );
}

#[test]
fn framing_reaches_a_turned_quantity_the_way_it_reaches_any_other() {
    // `+` shifts each thing written inside it, and a turn is written inside it
    // like anything else. `10` shifts, `i`'s coefficient does not — the shift
    // is a quantity added, not a coefficient multiplied.
    assert_eq!(quantity("|(+ 10 ([sum] 1 i))|").as_deref(), Some("21+i"));
    assert_eq!(quantity("|(+ i ([sum] 1 2))|").as_deref(), Some("3+2i"));
}
