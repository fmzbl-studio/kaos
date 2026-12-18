//! `| … |` — the numeric plane.
//!
//! The other pole of the emblem. Each operator keeps its abstract meaning and
//! finds what that becomes when the values are quantities, so arithmetic is not
//! enumerated here — it emerges. `$` assembles, and the free monoid on one
//! generator is the natural numbers, so assembling quantity is adding it.
//! `[M]` converges many into one, so it folds. `^` is an involution, so it
//! negates. Everything else is macros.
//!
//! The plane fires nothing, which is what keeps cost readable: you can see the
//! boundary, and you know it spends nothing.

mod support;

use rebis_lang::{format, invert_syntax, orchestrate, parse, Record};
use support::{empty_record, ScriptedOracle};

/// Run a program with no model available at all — anything that fires would
/// fail, so a passing test proves the plane is free.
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

#[test]
fn assembling_quantity_is_adding_it() {
    // `$` is the monoid operation of its plane. On text it concatenates; the
    // free monoid on one generator is the naturals, so on quantity it adds.
    assert_eq!(quantity("|($ 2 3)|").as_deref(), Some("5"));
    assert_eq!(quantity("|($ 1 2 3 4)|").as_deref(), Some("10"));
}

#[test]
fn zero_is_the_identity_of_the_assembly() {
    // I claimed the empty fold would give zero for free. It does not: a
    // mediator with no branches has nothing to mediate, and the parser refuses
    // it in both planes. Zero is the literal `0`, like every other numeral —
    // and it still behaves as the identity, which is the part that mattered.
    assert!(
        parse("|([sum])|").is_err(),
        "an empty fold is still a fold of nothing"
    );
    assert_eq!(quantity("|($ 5 0)|").as_deref(), Some("5"));
    assert_eq!(quantity("|($ 0 0)|").as_deref(), Some("0"));
}

#[test]
fn the_inverse_gives_subtraction_without_a_glyph() {
    // `-` is unavailable in the text plane — 256 of 257 library macro names are
    // hyphenated — and it turns out never to have been needed.
    assert_eq!(quantity("|(^ 7)|").as_deref(), Some("-7"));
    assert_eq!(quantity("|($ 10 (^ 3))|").as_deref(), Some("7"));
    // And it is an involution, exactly as in the text plane.
    assert_eq!(quantity("|(^ (^ 7))|").as_deref(), Some("7"));
}

#[test]
fn quantities_are_exact_and_never_floating() {
    // A third added three times is one. In binary floats it is not.
    assert_eq!(quantity("|($ 1/3 1/3 1/3)|").as_deref(), Some("1"));
    assert_eq!(quantity("|($ 1/2 1/3)|").as_deref(), Some("5/6"));
}

#[test]
fn a_mediator_folds() {
    // `[M]` converges many into one in both planes: results there, quantities
    // here, with the mediator naming the operation.
    assert_eq!(quantity("|([sum] 1 2 3)|").as_deref(), Some("6"));
    assert_eq!(quantity("|([product] 2 3 4)|").as_deref(), Some("24"));
    assert_eq!(quantity("|([max] 3 9 4)|").as_deref(), Some("9"));
    assert_eq!(quantity("|([min] 3 9 4)|").as_deref(), Some("3"));
}

#[test]
fn a_route_is_the_regime_the_arithmetic_works_in() {
    // `/` interprets its body under a regime: a model in the text plane, a
    // modulus here. This is what makes digital roots a special case rather
    // than a bolted-on feature.
    assert_eq!(quantity("|(/ 9 38)|").as_deref(), Some("2"));
    assert_eq!(quantity("|(/ 12 (^ 1))|").as_deref(), Some("11"));
}

#[test]
fn comparison_answers_the_protocol_the_gate_already_reads() {
    // The joint between the planes. A comparison yields 0 or 1, which is
    // exactly what `%` consumes — so numbers steer text-plane programs with no
    // new control flow at all.
    assert_eq!(quantity("|([less] 2 3)|").as_deref(), Some("1"));
    assert_eq!(quantity("|([less] 3 2)|").as_deref(), Some("0"));
    assert_eq!(quantity("|([same] 4 4)|").as_deref(), Some("1"));
    assert_eq!(
        quantity("|(% ([less] 2 3) 100 200)|").as_deref(),
        Some("100")
    );
    assert_eq!(
        quantity("|(% ([less] 3 2) 100 200)|").as_deref(),
        Some("200")
    );
}

#[test]
fn a_name_bound_here_is_computed_once_and_used_by_name() {
    assert_eq!(
        quantity("|(= n ($ 2 3) ([product] n n))|").as_deref(),
        Some("25")
    );
}

#[test]
fn recursion_is_a_macro_calling_itself_through_a_gate() {
    // The same shape every Rebis loop has. This is fib, and it is the reason
    // the plane needs no iteration form of its own.
    let fib = r"(
      (~ fib-pair (n a b)
        '(% ([same] ,n 0)
            ,a
            (fib-pair ($ ,n (^ 1)) ,b ($ ,a ,b))))
      (~ fib (n) '(fib-pair ,n 0 1))
      |(fib 10)|)";
    assert_eq!(quantity(fib).as_deref(), Some("55"));
}

#[test]
fn the_ladder_is_one_higher_order_macro() {
    // Fold the monoid n times and you have multiplication; fold that and you
    // have exponentiation; and it does not stop. Infinite arithmetic from one
    // macro, which is what "atomic enough to build the whole of math" meant.
    let ladder = r"(
      (~ add (a b) '($ ,a ,b))
      (~ hyper (op unit n x)
        '(% ([same] ,n 0)
            ,unit
            (,op ,x (hyper ,op ,unit ($ ,n (^ 1)) ,x))))
      (~ mul (n x) '(hyper add 0 ,n ,x))
      (~ pow (n x) '(hyper mul 1 ,n ,x))
      |([sum] (mul 3 4) (pow 3 2))|)";
    // Each level folds the one below it, so the argument is the count: mul 3 4
    // adds 4 three times (12), and pow 3 2 multiplies 2 three times (8).
    assert_eq!(quantity(ladder).as_deref(), Some("20"));
}

#[test]
fn text_becomes_quantity_only_through_a_crossing() {
    // A prompt cannot be asked in this plane, so it must be READ — and which
    // reading is the caller's choice, named by the mediator. A default reading
    // nobody picked would be a decision hidden in the runtime.
    assert_eq!(quantity(r#"|([length] "abc")|"#).as_deref(), Some("3"));
    assert_eq!(quantity(r#"|([gematria] "abc")|"#).as_deref(), Some("6"));
    // Bare text is refused rather than guessed at.
    assert!(quantity(r#"|"abc"|"#).is_none());
}

#[test]
fn a_program_can_read_its_own_size() {
    // The meta pole: `<>` is the program, and in this plane it is measured.
    let measured = quantity("|([atoms] <>)|").expect("a size");
    assert!(
        measured.parse::<i64>().is_ok_and(|n| n > 5),
        "expected the program's own length, got {measured:?}"
    );
}

#[test]
fn a_quantity_crosses_out_as_text_and_a_numeral_crosses_back_in() {
    // What lets the planes compose at all.
    let oracle = ScriptedOracle::answers(&[Some("ignored")]);
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate(
        &parse(r"(= n |($ 2 3)| |($ n 1)|)").unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(run.output.as_deref(), Some("6"));
    assert!(oracle.prompts().is_empty(), "still free");
}

#[test]
fn a_reading_that_has_no_answer_is_reported_not_invented() {
    let oracle = ScriptedOracle::answers(&[]);
    let mut record = empty_record();
    let run = orchestrate(&parse("|(/ 0 5)|").unwrap(), &mut record, &oracle);
    assert!(run.output.is_none());
    assert!(
        !run.diagnostics.is_empty(),
        "a regime of zero must be reported"
    );
}

#[test]
fn it_round_trips_and_the_dual_leaves_it_alone() {
    let source = "|($ 2 3)|";
    assert_eq!(format(&parse(source).unwrap()), source);
    assert_eq!(
        format(&invert_syntax(&parse(source).unwrap())),
        source,
        "arithmetic has no orientation"
    );
}

#[test]
fn an_empty_plane_is_a_syntax_error() {
    assert!(parse("||").is_err());
}

// ── std/measure ─────────────────────────────────────────────────────────────

#[test]
fn the_library_ladder_climbs_from_one_macro() {
    let source = r"((# std/measure) |([sum] (std-times 3 4) (std-power 3 2))|)";
    // 4 added three times, and 2 multiplied three times.
    assert_eq!(quantity(source).as_deref(), Some("20"));
}

#[test]
fn a_digital_root_needs_no_loop() {
    let source = r"((# std/measure) |([sum] (std-root 38) (std-root 9) (std-root 0))|)";
    // 2 + 9 + 0. Repeated digit-summing has a closed form, so this is one
    // modulus rather than an iteration.
    assert_eq!(quantity(source).as_deref(), Some("11"));
}

#[test]
fn a_threshold_is_something_a_yes_no_judge_could_not_express() {
    let source = r"((# std/measure) |([sum] (std-at-least 5 3) (std-at-least 2 3))|)";
    assert_eq!(quantity(source).as_deref(), Some("1"));
}

#[test]
fn std_next_was_already_fibonacci_and_now_says_so() {
    // `std/divine-geometry` has always been `(~ std-next (a b) '($ ,a ,b))`.
    // In the text plane that concatenates tally marks and the host counts their
    // length; in this plane the same source, unchanged, is addition. The hack
    // was right all along — it just had no numbers to be right about.
    let source = r"((# std/divine-geometry) |(std-next (std-next 3 5) 8)|)";
    assert_eq!(quantity(source).as_deref(), Some("16"));
}

#[test]
fn counting_the_record_replaces_a_gate_that_used_to_cost_a_call() {
    // std/memory's std-recalled asks a MODEL whether a topic is remembered.
    // This counts, which is free — and can ask "enough", which the judge could
    // not ask at all.
    let oracle = ScriptedOracle::answers(&[]);
    let mut record = Record::from_texts(&[
        "the retry queue drops messages",
        "the retry queue stalls on restart",
    ]);
    let run = orchestrate(
        &parse(r"((# std/measure) |(std-known retry)|)").unwrap(),
        &mut record,
        &oracle,
    );
    assert_eq!(run.output.as_deref(), Some("2"));
    assert!(oracle.prompts().is_empty(), "counting is free");
}

// ── `+`: framing, in the plane where the values are quantities ─────────────

/// The operator's one abstract meaning, applied to quantity.
///
/// A framing reaches every prompt in its scope, not the scope's answer. Say
/// that with quantities in it and you get map: every number written inside is
/// shifted, and the fold then sees the shifted ones.
#[test]
fn framing_reaches_every_quantity_written_inside_it() {
    // Ten added to each of three, then summed: 11 + 12 + 13.
    assert_eq!(quantity("|(+ 10 ([sum] 1 2 3))|").as_deref(), Some("36"));
    // Not 16 — that reading applies the framing to the ANSWER, which is `$`
    // and needs no second operator.
    assert_ne!(quantity("|(+ 10 ([sum] 1 2 3))|").as_deref(), Some("16"));
    // It reaches through every form on the way down, at any depth: three
    // leaves, each shifted, and the folds then see the shifted ones.
    assert_eq!(
        quantity("|(+ 1 ([product] ([sum] 1 1) 3))|").as_deref(),
        Some("16") // (2 + 2) * 4
    );
}

#[test]
fn framings_accumulate_rather_than_shadow() {
    // The text plane's rule: an inner `+` adds to the outer one, so a prompt
    // sees everything written around it. Here each leaf takes 2 + 3.
    assert_eq!(quantity("|(+ 2 (+ 3 ([sum] 1 1)))|").as_deref(), Some("12"));
    // And the inner framing itself is NOT shifted by the outer one — a
    // framing is written, not computed under the framings around it. Were it
    // otherwise the three would arrive as five and each leaf would take seven.
    assert_ne!(quantity("|(+ 2 (+ 3 ([sum] 1 1)))|").as_deref(), Some("16"));
    // And leaving the inner scope leaves only the inner framing behind.
    assert_eq!(
        quantity("|(+ 2 ([sum] (+ 3 1) 1))|").as_deref(),
        Some("9") // (1+3+2) + (1+2)
    );
}

/// The rule that decides what "written inside" means, and the one worth
/// stating: a name is not a literal.
///
/// A name stands for a quantity settled elsewhere — the shift already applied
/// where the value was written — exactly as a port's value in the text plane
/// arrives worded and is not framed a second time. Without this, a bound name
/// used twice would take the shift twice and `=` would stop meaning what it
/// means in every other form.
#[test]
fn a_framing_shifts_what_is_written_not_what_a_name_stands_for() {
    // The 5 is written here and takes the shift once; both uses of `x` read
    // what it settled to. 15 + 15, not 25.
    assert_eq!(quantity("|(+ 10 (= x 5 ($ x x)))|").as_deref(), Some("30"));
    // A value bound OUTSIDE the framing is untouched by it.
    assert_eq!(quantity("|(= x 5 (+ 10 ($ x x)))|").as_deref(), Some("10"));
    // A measure of the run is not written either: it is read, like a recall.
    assert_eq!(quantity("|(+ 10 ([calls] <>))|").as_deref(), Some("0"));
}

#[test]
fn a_framing_is_itself_a_quantity_and_may_be_computed() {
    assert_eq!(
        quantity("|(+ ([sum] 1 2) ([sum] 1 1))|").as_deref(),
        Some("8")
    );
    assert_eq!(quantity("|(+ (^ 1) ([sum] 5 5))|").as_deref(), Some("8"));
    // Centring a sample on its own mean — the shape statistics wanted and
    // could not write before this.
    assert_eq!(
        quantity("|(= mean 5 ([sum] (+ (^ mean) ([sum] 3 5 7))))|").as_deref(),
        Some("0")
    );
}

/// Framing is still framing when the plane changes, so a program that reads
/// naturally in one reads the same way in the other.
#[test]
fn the_two_planes_frame_by_the_same_rule() {
    // Both distribute over the scope rather than over its answer; only the
    // values differ. The text-plane half is covered in `context.rs` — this is
    // the statement that the numeric half did not invent a second rule.
    assert_eq!(quantity("|(+ 0 ([sum] 1 2 3))|").as_deref(), Some("6"));
    let framed = parse("(+ \"be brief\" |(+ 1 ([sum] 1 1))|)").expect("parse");
    assert!(format(&framed).contains('+'), "{}", format(&framed));
}

// ── the crossings the plane still lacked ──────────────────────────────────

/// A fold tells you the total; nothing told you how many there were.
///
/// Without variadic macros a caller could only write the count in by hand,
/// which is wrong the moment the sample changes — and a mean needs both.
#[test]
fn a_mediation_can_count_its_branches_without_reading_them() {
    assert_eq!(quantity("|([count] 4 9 2 7)|").as_deref(), Some("4"));
    assert_eq!(quantity("|([count] 1)|").as_deref(), Some("1"));
    // The mean of a sample, without knowing its size in advance.
    assert_eq!(
        quantity("|([product] ([sum] 2 4 9) ([reciprocal] ([count] 2 4 9)))|").as_deref(),
        Some("5")
    );
}

#[test]
fn magnitude_is_a_crossing_rather_than_three_nested_forms() {
    assert_eq!(quantity("|([abs] ($ 3 (^ 10)))|").as_deref(), Some("7"));
    assert_eq!(quantity("|([abs] 7)|").as_deref(), Some("7"));
    assert_eq!(quantity("|([abs] 0)|").as_deref(), Some("0"));
    // A deviation from a mean, which is what wanted it.
    assert_eq!(
        quantity("|(= m 5 ([abs] ($ 2 (^ m))))|").as_deref(),
        Some("3")
    );
}

/// Exactness compounds under iteration, and this is the way back down.
///
/// Newton's method on nine converges to a value that IS three to eleven
/// figures and prints as a ratio of eleven-digit integers. A plane with no way
/// to step onto a coarser grid eventually answers something no one can read —
/// the complaint about floats, arriving from the other direction.
#[test]
fn a_program_can_ask_for_a_coarser_grid_at_a_bound_it_names() {
    assert_eq!(
        quantity("|([round] (76293945313 . 25431315104) 100)|").as_deref(),
        None,
        "a ratio is written with the plane's own operators, not a dotted pair"
    );
    // Written the plane's way: numerator over denominator.
    let newton = "|([round] ([product] 76293945313 ([reciprocal] 25431315104)) 100)|";
    assert_eq!(quantity(newton).as_deref(), Some("3"));
    // The grid is the caller's choice, and a value already on it is unmoved.
    assert_eq!(
        quantity("|([round] ([product] 1 ([reciprocal] 3)) 3)|").as_deref(),
        Some("1/3")
    );
    assert_eq!(
        quantity("|([round] ([product] 1 ([reciprocal] 3)) 1)|").as_deref(),
        Some("0")
    );
    // The best approximation on the grid, not merely a near one: 22/7 beats
    // 3 for pi under seven, and 311/99 is the one a naive truncation misses.
    let pi = "([product] 314159265359 ([reciprocal] 100000000000))";
    assert_eq!(
        quantity(&format!("|([round] {pi} 10)|")).as_deref(),
        Some("22/7")
    );
    assert_eq!(
        quantity(&format!("|([round] {pi} 99)|")).as_deref(),
        Some("311/99")
    );
}

/// The crossing back: a quantity written into a prompt.
///
/// The mediators carry text into the plane; this is the only way out. Without
/// it a program could compute a bound and then have no way to say what it was.
#[test]
fn a_quantity_can_be_written_into_the_text_it_decided() {
    let oracle = ScriptedOracle::answers(&[Some("noted")]);
    let mut record: Record = empty_record();
    let program = parse(r#"($ "keep it under " |(std-times 2 3)| " lines")"#);
    // The macro is not imported here, so this is the bare form.
    drop(program);
    let source = r#"($ "keep it under " |([product] 2 3)| " lines")"#;
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert_eq!(run.output.as_deref(), Some("noted"));
    assert_eq!(
        oracle.prompts().first().map(String::as_str),
        Some("keep it under 6 lines"),
        "{:?}",
        oracle.prompts()
    );
}

#[test]
fn a_reading_that_fails_leaves_the_text_alone_rather_than_stopping_the_run() {
    let oracle = ScriptedOracle::answers(&[Some("noted")]);
    let mut record: Record = empty_record();
    let source = r#"($ "count: " |($ "seven" 1)|)"#;
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert_eq!(run.output.as_deref(), Some("noted"));
    assert_eq!(
        oracle.prompts().first().map(String::as_str),
        Some("count: ")
    );
}

#[test]
fn the_new_forms_survive_the_canvas_and_the_formatter() {
    for source in [
        "|(+ 10 ([sum] 1 2 3))|",
        "|([count] 1 2)|",
        "|([abs] (^ 3))|",
        "|([round] 3 2)|",
    ] {
        let parsed = parse(source).expect("parse");
        let printed = format(&parsed);
        assert_eq!(
            parse(&printed).expect("reparse"),
            parsed,
            "{source} printed as {printed}"
        );
        assert_eq!(invert_syntax(&invert_syntax(&parsed)), parsed, "{source}");
    }
}

// ── the two footguns the plane had ────────────────────────────────────────

/// A numeral answers with its own figures, so a constant can be bound.
///
/// Before this, `(= n 5 …)` declined — a bare symbol produced nothing, so the
/// name stood for nothing — and a program had to write `(= n |5| …)` to bind a
/// number it had already written plainly. It cost two macros in `std/list`
/// their obvious shape.
///
/// Nothing could depend on the old behaviour, because the old behaviour was an
/// answer of nothing.
#[test]
fn a_numeral_can_be_bound_without_a_boundary_around_it() {
    let oracle = ScriptedOracle::answers(&[Some("ok")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= n 5 ($ "n=" n))"#).expect("parse"),
        &mut record,
        &oracle,
    );
    assert!(run.diagnostics.is_empty(), "{:?}", run.diagnostics);
    assert_eq!(oracle.prompts(), vec!["n=5".to_string()]);

    // Fractions and negatives are numerals too.
    for (source, expected) in [
        (r#"(= n 3/4 ($ "n=" n))"#, "n=3/4"),
        (r#"(= n -7 ($ "n=" n))"#, "n=-7"),
    ] {
        let oracle = ScriptedOracle::answers(&[Some("ok")]);
        let mut record = empty_record();
        let _ = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
        assert_eq!(oracle.prompts(), vec![expected.to_string()]);
    }

    // An ordinary word still answers nothing, as it always has.
    let oracle = ScriptedOracle::answers(&[Some("ok")]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"(= n hello ($ "n=" n))"#).expect("parse"),
        &mut record,
        &oracle,
    );
    assert!(
        !run.diagnostics.is_empty(),
        "a bare word should still decline"
    );
}

/// Comparing two numerals as TEXT is refused, not answered.
///
/// Text order is not number order: `"10" < "9"` holds and `10 < 9` does not.
/// Once `[less]` became free over text there were two readings one character
/// apart, and answering either way is a silent wrong answer to half the
/// programs that write it. So it refuses, and the diagnostic names the fix.
#[test]
fn comparing_numerals_as_text_refuses_rather_than_answering_the_wrong_one() {
    let oracle = ScriptedOracle::answers(&[]);
    let mut record = empty_record();
    let run = orchestrate(
        &parse(r#"([less] "10" "9")"#).expect("parse"),
        &mut record,
        &oracle,
    );
    assert_eq!(run.output, None, "it must not answer");
    assert!(
        run.diagnostics
            .iter()
            .any(|d| d.to_string().contains("| |")),
        "the diagnostic should name the boundary: {:?}",
        run.diagnostics
    );
    // The numeric plane is unchanged and still right.
    assert_eq!(quantity("|([less] 10 9)|").as_deref(), Some("0"));
    assert_eq!(quantity("|([less] 9 10)|").as_deref(), Some("1"));
}

#[test]
fn ords_and_text_round_trip() {
    // The crossing pair: text into codepoints, codepoints back into text.
    // Together they make a cipher writable in the language itself.
    assert_eq!(quantity("|([ords] \"AB\")|").as_deref(), Some("(65 66)"));
    assert_eq!(quantity("|([text] 72 101 108)|").as_deref(), Some("Hel"));
    assert_eq!(
        quantity("|([text] ([ords] \"HELLO\"))|").as_deref(),
        Some("HELLO")
    );
    // A Caesar shift written entirely on the numeric plane: map, wrap, re-read.
    assert_eq!(
        quantity("|([text] ([sum] 3 ([ords] \"A\")))|").as_deref(),
        Some("D")
    );
}
