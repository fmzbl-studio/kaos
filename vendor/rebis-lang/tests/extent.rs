//! Extent — one quantity, or many.
//!
//! Linear algebra in the numeric plane, and no glyph added to get it. A quoted
//! list is a vector, a list of those is a matrix, and every operator the plane
//! already had means over many what it meant over one: `$` adds, `^` negates,
//! `[product]` contracts, `[reciprocal]` inverts. Five mediations name what
//! arrangement has that arithmetic does not.
//!
//! Every test here runs with no model available at all, so a passing suite is
//! also the proof that none of it costs anything.

mod support;

use rebis_lang::{orchestrate, parse, Record};
use support::{empty_record, ScriptedOracle};

fn quantity(source: &str) -> Option<String> {
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(
        oracle.prompts().is_empty(),
        "the numeric plane fired a model: {:?}",
        oracle.prompts()
    );
    run.output
}

fn refusal(source: &str) -> String {
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(&parse(source).expect("parse"), &mut record, &oracle);
    assert!(run.output.is_none(), "{source} was expected to refuse");
    run.diagnostics
        .iter()
        .map(std::string::ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

// ── what a many is written as ──────────────────────────────────────────────

/// The quote is what makes it many, exactly as it is what makes a list a list
/// in the other plane. A group stays a sequence and answers its last.
#[test]
fn a_quoted_list_is_a_vector_and_a_group_is_still_a_sequence() {
    assert_eq!(quantity("|'(1 2 3)|").as_deref(), Some("(1 2 3)"));
    // A group headed by a symbol is a call, so a sequence is written with
    // something else in front — the reading is the syntax plane's, unchanged.
    assert_eq!(quantity("|(($ 1 1) 3)|").as_deref(), Some("3"));
    assert_eq!(
        quantity("|'('(1 2) '(3 4))|").as_deref(),
        Some("('(1 2) '(3 4))")
    );
}

/// Elements are quantity forms, not inert syntax — nothing in this plane costs
/// anything to evaluate, so a vector can be built out of what a run worked out.
#[test]
fn the_elements_of_a_written_vector_are_computed() {
    assert_eq!(quantity("|'(([sum] 1 2) 5)|").as_deref(), Some("(3 5)"));
    assert_eq!(
        quantity("|(= x 4 '(x ([product] x x)))|").as_deref(),
        Some("(4 16)")
    );
}

/// A flat quantity is unchanged in every respect, which is the same promise the
/// quarter turn made and had to keep.
#[test]
fn one_quantity_answers_exactly_what_it_always_did() {
    assert_eq!(quantity("|($ 2 3)|").as_deref(), Some("5"));
    assert_eq!(quantity("|([sum] 1 2 3)|").as_deref(), Some("6"));
    assert_eq!(quantity("|([product] i i)|").as_deref(), Some("-1"));
    assert_eq!(quantity("|(^ 7)|").as_deref(), Some("-7"));
    assert_eq!(quantity("|(/ 12 17)|").as_deref(), Some("5"));
}

// ── the operators, over many ───────────────────────────────────────────────

/// `$` is the monoid operation of its plane. Over many it is the same monoid
/// with a shape on it, so the shapes have to agree.
#[test]
fn assembling_many_adds_them_side_by_side() {
    assert_eq!(quantity("|($ '(1 2) '(3 4))|").as_deref(), Some("(4 6)"));
    assert_eq!(
        quantity("|($ '('(1 2) '(3 4)) '('(10 20) '(30 40)))|").as_deref(),
        Some("('(11 22) '(33 44))")
    );
    let refused = refusal("|($ '(1 2) '(3 4 5))|");
    assert!(refused.contains("one shape on both sides"), "{refused}");
}

/// A lone quantity is not a vector of any shape. Scaling it in is `[product]`,
/// shifting it in is `+`, and the diagnostic names both rather than guessing.
#[test]
fn a_lone_quantity_is_scaled_in_and_shifted_in_but_never_added_in() {
    let refused = refusal("|($ 1 '(1 2))|");
    assert!(refused.contains("`[product]`"), "{refused}");
    assert!(refused.contains('+'), "{refused}");
    assert_eq!(quantity("|([product] 3 '(1 2))|").as_deref(), Some("(3 6)"));
    assert_eq!(quantity("|(+ 10 '(1 2))|").as_deref(), Some("(11 12)"));
}

/// `^` is an involution wherever it is written, and negating an extent is
/// negating its entries.
#[test]
fn the_inverse_reaches_the_entries_and_is_still_its_own_undoing() {
    assert_eq!(quantity("|(^ '(1 2))|").as_deref(), Some("(-1 -2)"));
    assert_eq!(quantity("|(^ (^ '(1 2)))|").as_deref(), Some("(1 2)"));
    assert_eq!(
        quantity("|($ '(5 5) (^ '(1 2)))|").as_deref(),
        Some("(4 3)")
    );
}

/// One product with four readings, and the shapes decide which — which is a
/// fact about the subject rather than about this language.
#[test]
fn the_product_scales_contracts_maps_and_composes() {
    assert_eq!(quantity("|([product] 3 '(1 2))|").as_deref(), Some("(3 6)"));
    assert_eq!(
        quantity("|([product] '(1 2) '(3 4))|").as_deref(),
        Some("11")
    );
    assert_eq!(
        quantity("|([product] '('(1 2) '(3 4)) '(1 1))|").as_deref(),
        Some("(3 7)")
    );
    assert_eq!(
        quantity("|([product] '(1 1) '('(1 2) '(3 4)))|").as_deref(),
        Some("(4 6)")
    );
    assert_eq!(
        quantity("|([product] '('(1 2) '(3 4)) '('(0 1) '(1 0)))|").as_deref(),
        Some("('(2 1) '(4 3))")
    );
    let refused = refusal("|([product] '(1 2 3) '(1 2))|");
    assert!(refused.contains("contracts the last axis"), "{refused}");
}

/// A fold converges the many it was given. One extent IS a many, which is what
/// keeps `([sum] '(2 4 9))` at fifteen while `([sum] u v)` answers a vector.
#[test]
fn a_fold_of_one_extent_converges_its_elements() {
    assert_eq!(quantity("|([sum] '(2 4 9))|").as_deref(), Some("15"));
    assert_eq!(quantity("|([product] '(2 4 9))|").as_deref(), Some("72"));
    assert_eq!(quantity("|([max] '(2 9 4))|").as_deref(), Some("9"));
    assert_eq!(
        quantity("|([sum] '(1 2) '(3 4))|").as_deref(),
        Some("(4 6)")
    );
    assert_eq!(
        quantity("|([max] '(1 5) '(4 2))|").as_deref(),
        Some("(4 5)")
    );
    // Summing a matrix converges its ROWS, because that is what it holds.
    assert_eq!(
        quantity("|([sum] '('(1 2) '(3 4)))|").as_deref(),
        Some("(4 6)")
    );
}

/// The empty list folds to the operation's identity, and counts as none.
#[test]
fn the_empty_extent_folds_to_the_identity() {
    assert_eq!(quantity("|([sum] '())|").as_deref(), Some("0"));
    assert_eq!(quantity("|([product] '())|").as_deref(), Some("1"));
    assert_eq!(quantity("|([count] '())|").as_deref(), Some("0"));
    assert_eq!(quantity("|([empty] '())|").as_deref(), Some("1"));
}

/// Everything that says something about a quantity reaches the leaves and
/// leaves the arrangement alone.
#[test]
fn the_entrywise_readings_reach_the_leaves() {
    assert_eq!(
        quantity("|([conjugate] '(($ 1 i) 2))|").as_deref(),
        Some("(1-i 2)")
    );
    assert_eq!(
        quantity("|([flat] '(($ 1 i) 2))|").as_deref(),
        Some("(1 2)")
    );
    assert_eq!(
        quantity("|([turned] '(($ 1 i) 2))|").as_deref(),
        Some("(1 0)")
    );
    assert_eq!(
        quantity("|([round] '(1/3 2/7) 2)|").as_deref(),
        Some("(1/2 1/2)")
    );
    assert_eq!(quantity("|(/ 3 '(4 5 6))|").as_deref(), Some("(1 2 0)"));
}

/// The norm is the sum of the entries' own norms, so it is exact at every
/// depth; the size is its root, when there is one.
#[test]
fn the_size_is_exact_or_it_says_so() {
    assert_eq!(quantity("|([norm] '(3 4))|").as_deref(), Some("25"));
    assert_eq!(quantity("|([abs] '(3 4))|").as_deref(), Some("5"));
    assert_eq!(
        quantity("|([norm] '('(1 2) '(3 4)))|").as_deref(),
        Some("30")
    );
    let refused = refusal("|([abs] '(1 1))|");
    assert!(refused.contains("`[norm]`"), "{refused}");
}

/// A root the plane has, exactly — including the one a negative quantity has,
/// since the turn is precisely the thing whose square is `^1`.
#[test]
fn a_root_is_exact_or_refused_and_a_negative_one_is_turned() {
    assert_eq!(quantity("|([root] 16)|").as_deref(), Some("4"));
    assert_eq!(quantity("|([root] 9/4)|").as_deref(), Some("3/2"));
    assert_eq!(quantity("|([root] (^ 4))|").as_deref(), Some("2i"));
    assert!(refusal("|([root] 2)|").contains("irrational"));
}

// ── arrangement ────────────────────────────────────────────────────────────

/// Two reflections about different things: the arrangement across its
/// diagonal, and each quantity across the line.
#[test]
fn a_transpose_reflects_the_arrangement_and_a_conjugate_reflects_the_entries() {
    assert_eq!(
        quantity("|([transpose] '('(1 2 3) '(4 5 6)))|").as_deref(),
        Some("('(1 4) '(2 5) '(3 6))")
    );
    assert_eq!(
        quantity("|([transpose] ([transpose] '('(1 2 3) '(4 5 6))))|").as_deref(),
        Some("('(1 2 3) '(4 5 6))")
    );
    // A vector has no orientation to reflect, and the diagnostic says how to
    // give it one.
    let refused = refusal("|([transpose] '(1 2 3))|");
    assert!(refused.contains("as one row"), "{refused}");
    assert_eq!(
        quantity("|([transpose] '('(1 2 3)))|").as_deref(),
        Some("('(1) '(2) '(3))")
    );
}

/// Exactly zero, or exactly not. The whole reason this plane refused floats.
#[test]
fn a_determinant_is_exact() {
    assert_eq!(
        quantity("|([determinant] '('(1 2) '(3 4)))|").as_deref(),
        Some("-2")
    );
    assert_eq!(
        quantity("|([determinant] '('(1 2 3) '(4 5 6) '(7 8 10)))|").as_deref(),
        Some("-3")
    );
    assert_eq!(
        quantity("|([determinant] '('(1/2 1/3) '(1/4 1/5)))|").as_deref(),
        Some("1/60")
    );
    assert_eq!(
        quantity("|([determinant] '('(1 2) '(2 4)))|").as_deref(),
        Some("0")
    );
    assert_eq!(
        quantity("|([determinant] ([identity] 5))|").as_deref(),
        Some("1")
    );
}

/// The inverse follows whatever the multiplication is. Here that is the matrix
/// product, so `[reciprocal]` is the matrix inverse — and it is exact.
#[test]
fn the_reciprocal_of_many_is_the_matrix_inverse() {
    assert_eq!(
        quantity("|([reciprocal] '('(1 2) '(3 4)))|").as_deref(),
        Some("('(-2 1) '(3/2 -1/2))")
    );
    assert_eq!(
        quantity("|(= m '('(1 2) '(3 4)) ([product] m ([reciprocal] m)))|").as_deref(),
        Some("('(1 0) '(0 1))")
    );
    assert_eq!(quantity("|([reciprocal] 4)|").as_deref(), Some("1/4"));
    let refused = refusal("|([reciprocal] '('(1 1) '(1 1)))|");
    assert!(refused.contains("singular"), "{refused}");
}

/// The exact answer, rather than an approximation of one.
#[test]
fn a_solved_system_is_the_answer() {
    assert_eq!(
        quantity("|([solve] '('(2 1) '(1 3)) '(5 10))|").as_deref(),
        Some("(1 3)")
    );
    // Several right-hand sides at once, in one elimination.
    assert_eq!(
        quantity("|([solve] '('(2 1) '(1 3)) '('(5 1) '(10 0)))|").as_deref(),
        Some("('(1 3/5) '(3 -1/5))")
    );
    // Exact where floating point would not be.
    assert_eq!(
        quantity("|([solve] '('(1/3 1/5) '(1/7 1/11)) '(1 1))|").as_deref(),
        Some("(-63 110)")
    );
    let refused = refusal("|([solve] '('(1 1) '(1 1)) '(1 2))|");
    assert!(refused.contains("singular"), "{refused}");
    assert!(refused.contains("rank"), "{refused}");
}

/// Rank says WHY a system has no single answer, which is the question a program
/// asks the moment `[solve]` refuses.
#[test]
fn rank_counts_the_independent_rows() {
    assert_eq!(
        quantity("|([rank] '('(1 2) '(2 4)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        quantity("|([rank] '('(1 2) '(3 4)))|").as_deref(),
        Some("2")
    );
    assert_eq!(
        quantity("|([rank] '('(1 2 3) '(4 5 6) '(7 8 9)))|").as_deref(),
        Some("2")
    );
}

/// The unit of the product, at a size a run decided — and bounded, because it
/// is the one form here that makes entries out of a number.
#[test]
fn the_identity_is_conjured_within_a_bound() {
    assert_eq!(
        quantity("|([identity] 3)|").as_deref(),
        Some("('(1 0 0) '(0 1 0) '(0 0 1))")
    );
    assert_eq!(
        quantity("|(= m '('(1 2) '(3 4)) ([product] m ([identity] 2)))|").as_deref(),
        Some("('(1 2) '(3 4))")
    );
    assert!(refusal("|([identity] 1000)|").contains("bound"));
    assert!(refusal("|([identity] 0)|").contains("at least one row"));
    assert!(refusal("|([identity] 3/2)|").contains("whole number"));
}

// ── what one quantity has and many does not ────────────────────────────────

/// A gate reads one decision, a regime is one modulus, an order relates two
/// points on a line. Each says what it wanted rather than reading the first
/// entry, which would be a wrong answer in the shape of a right one.
#[test]
fn everything_that_needs_one_quantity_refuses_many() {
    assert!(refusal("|([less] '(1) '(2))|").contains("needs one quantity"));
    assert!(refusal("|(% '(1) 1 0)|").contains("a gate"));
    assert!(refusal("|(+ '(1 2) 3)|").contains("a framing"));
    // `[same]` is structural and needs no line to sit on, so it reads an extent
    // as readily as a number.
    assert_eq!(quantity("|([same] '(1 2) '(1 2))|").as_deref(), Some("1"));
    assert_eq!(quantity("|([same] '(1 2) '(1 3))|").as_deref(), Some("0"));
}

/// Counting reads an extent as readily as it counts branches.
#[test]
fn counting_reads_an_extent() {
    assert_eq!(quantity("|([count] '(4 9 2 7))|").as_deref(), Some("4"));
    assert_eq!(
        quantity("|([count] '('(1 2) '(3 4)))|").as_deref(),
        Some("2")
    );
    assert_eq!(
        quantity("|([count] ([transpose] '('(1 2 3))))|").as_deref(),
        Some("3")
    );
    assert_eq!(quantity("|([count] 1 2 3)|").as_deref(), Some("3"));
    assert_eq!(quantity("|([empty] '(1 2))|").as_deref(), Some("0"));
}

// ── crossing out, and back in ──────────────────────────────────────────────

/// SPEC property 3 for many: a lone quantity crosses out as its figures, an
/// extent as the list it is — a value the rest of the language already carries.
#[test]
fn an_extent_crosses_out_as_a_list_and_reads_back_in_as_itself() {
    assert_eq!(
        quantity("(= v |([product] 3 '(1 2))| |([sum] v)|)").as_deref(),
        Some("9")
    );
    assert_eq!(
        quantity("(= v |([product] 3 '(1 2))| |([count] v)|)").as_deref(),
        Some("2")
    );
    assert_eq!(
        quantity("(= v |([solve] '('(2 0) '(0 4)) '(6 8))| |([product] v v)|)").as_deref(),
        Some("13")
    );
    // And it is syntax, so it spreads and destructures like any other list.
    assert_eq!(
        quantity("((# std/list) (= v |'(7 8 9)| (std-first ,v)))").as_deref(),
        Some("7")
    );
    assert_eq!(
        quantity("((# std/list) (= v |'(7 8 9)| (std-rest ,v)))").as_deref(),
        Some("(8 9)")
    );
}

/// A name bound in either plane reads in either plane, which is what makes the
/// two compose at all.
#[test]
fn a_bound_list_reads_as_an_extent_wherever_it_was_bound() {
    assert_eq!(quantity("(= v '(1 2 3) |([sum] v)|)").as_deref(), Some("6"));
    assert_eq!(
        quantity("(= m '('(1 2) '(3 4)) |([determinant] m)|)").as_deref(),
        Some("-2")
    );
    assert_eq!(
        quantity("|(= v '(1 2) (= w '(3 4) ([product] v w)))|").as_deref(),
        Some("11")
    );
}

/// Composition carries the answer forward as `it`, over many exactly as over
/// one.
#[test]
fn an_arrow_carries_an_extent_forward() {
    assert_eq!(quantity("|(-> '(1 2) ([sum] it))|").as_deref(), Some("3"));
    assert_eq!(
        quantity("|(-> '('(1 2) '(3 4)) ([determinant] it))|").as_deref(),
        Some("-2")
    );
}

/// A ragged list is a fine value — it is just a list — but it has no width, and
/// everything that needs one says so.
#[test]
fn a_ragged_extent_is_held_and_refused_where_a_shape_was_needed() {
    assert_eq!(quantity("|'(1 '(2 3))|").as_deref(), Some("(1 '(2 3))"));
    let refused = refusal("|([product] '(1 '(2 3)) '(1 2))|");
    assert!(refused.contains("ragged"), "{refused}");
}

/// The shape the examples paper uses: readings arrive one quantity per port,
/// and the program writes the vector — because text may never become structure,
/// and a policy's weights belong where the policy is.
#[test]
fn a_weighting_is_written_and_the_readings_are_bound() {
    assert_eq!(
        quantity(
            "|(= pass 9/10
                (= speed 3/5
                  (= size 1/2
                    (= weights '(1/2 1/3 1/6)
                      ([product] weights '(pass speed size))))))|"
        )
        .as_deref(),
        Some("11/15")
    );
    // And it decides, because a comparison answers what `%` already reads.
    assert_eq!(
        quantity(
            "|(= pass 9/10
                (= readings '(pass 3/5 1/2)
                  (% ([more] ([product] '(1/2 1/3 1/6) readings) 4/5) 1 0)))|"
        )
        .as_deref(),
        Some("0")
    );
}

/// Nothing in the plane fires, and that includes all of this. Every test in
/// this file runs with no model at all, and this one says so out loud.
#[test]
fn the_whole_of_it_is_free() {
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(
        &parse(
            "|(= a '('(2 1) '(1 3))
                (= b '(5 10)
                  ([sum] ([solve] a b) ([reciprocal] a) 0)))|",
        )
        .expect("parse"),
        &mut record,
        &oracle,
    );
    assert!(oracle.prompts().is_empty());
    let _ = run.output;
}
