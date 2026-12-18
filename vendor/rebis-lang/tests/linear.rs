//! `std/linear` — the vocabulary on top of the extent.
//!
//! Sixty-four macros, none of them a primitive: every one is written in Rebis
//! out of operators that were already there, which is the same claim `std/list`
//! makes and the same file where it is either true or it is not.
//!
//! Everything here runs with no model available, so the suite doubles as the
//! proof that a program can invert a matrix, solve a system and weigh its own
//! numbers without spending a single model call.

mod support;

use rebis_lang::{orchestrate, parse, Record};
use support::{empty_record, ScriptedOracle};

fn linear(expression: &str) -> Option<String> {
    let source = format!("((# std/linear) {expression})");
    let oracle = ScriptedOracle::answers(&[]);
    let mut record: Record = empty_record();
    let run = orchestrate(&parse(&source).expect("parse"), &mut record, &oracle);
    assert!(
        oracle.prompts().is_empty(),
        "a linear algebra macro fired a model: {:?}",
        oracle.prompts()
    );
    run.output
}

/// The module is free, entirely. Nothing in it can fire, because everything in
/// it is in the numeric plane.
#[test]
fn every_macro_in_the_module_is_free() {
    assert_eq!(
        linear("|(std-solved (std-transposed '('(2 1) '(1 3))) '(5 10))|").as_deref(),
        Some("(1 3)")
    );
}

// ── shape ──────────────────────────────────────────────────────────────────

#[test]
fn shape_is_read_off_the_arrangement() {
    assert_eq!(linear("|(std-entries '(1 2 3))|").as_deref(), Some("3"));
    assert_eq!(
        linear("|(std-rows '('(1 2 3) '(4 5 6)))|").as_deref(),
        Some("2")
    );
    assert_eq!(
        linear("|(std-columns '('(1 2 3) '(4 5 6)))|").as_deref(),
        Some("3")
    );
    assert_eq!(
        linear("|(std-square '('(1 2) '(3 4)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-square '('(1 2 3) '(4 5 6)))|").as_deref(),
        Some("0")
    );
}

// ── taking one apart ───────────────────────────────────────────────────────

/// Recursion through the gate, exactly as every other loop in the language is.
/// There is no indexing operator and there does not need to be.
#[test]
fn an_entry_is_reached_by_stepping_past_the_head() {
    assert_eq!(linear("|(std-entry 1 '(7 8 9))|").as_deref(), Some("7"));
    assert_eq!(linear("|(std-entry 2 '(7 8 9))|").as_deref(), Some("8"));
    assert_eq!(linear("|(std-entry 3 '(7 8 9))|").as_deref(), Some("9"));
    // A matrix's elements are its rows.
    assert_eq!(
        linear("|(std-entry 2 '('(1 2) '(3 4)))|").as_deref(),
        Some("(3 4)")
    );
}

#[test]
fn rows_and_columns_are_taken_by_number() {
    assert_eq!(
        linear("|(std-row-of 1 '('(1 2 3) '(4 5 6)))|").as_deref(),
        Some("(1 2 3)")
    );
    assert_eq!(
        linear("|(std-column-of 3 '('(1 2 3) '(4 5 6)))|").as_deref(),
        Some("(3 6)")
    );
}

/// A vector has no orientation until something needs it to have one.
#[test]
fn a_vector_becomes_a_row_or_a_column_when_it_has_to() {
    assert_eq!(
        linear("|(std-as-row '(1 2 3))|").as_deref(),
        Some("('(1 2 3))")
    );
    assert_eq!(
        linear("|(std-as-column '(1 2 3))|").as_deref(),
        Some("('(1) '(2) '(3))")
    );
}

// ── arithmetic ─────────────────────────────────────────────────────────────

#[test]
fn arithmetic_over_many_is_the_arithmetic_that_was_already_there() {
    assert_eq!(
        linear("|(std-add '(1 2) '(3 4))|").as_deref(),
        Some("(4 6)")
    );
    assert_eq!(
        linear("|(std-minus '(5 5) '(1 2))|").as_deref(),
        Some("(4 3)")
    );
    assert_eq!(linear("|(std-negated '(1 2))|").as_deref(), Some("(-1 -2)"));
    assert_eq!(
        linear("|(std-scaled-by 3 '('(1 2) '(3 4)))|").as_deref(),
        Some("('(3 6) '(9 12))")
    );
    assert_eq!(
        linear("|(std-zeroed '('(1 2) '(3 4)))|").as_deref(),
        Some("('(0 0) '(0 0))")
    );
}

#[test]
fn the_products_each_have_their_name() {
    assert_eq!(linear("|(std-dot '(1 2) '(3 4))|").as_deref(), Some("11"));
    assert_eq!(
        linear("|(std-image '('(1 2) '(3 4)) '(1 1))|").as_deref(),
        Some("(3 7)")
    );
    assert_eq!(
        linear("|(std-composed '('(1 2) '(3 4)) ([identity] 2))|").as_deref(),
        Some("('(1 2) '(3 4))")
    );
    assert_eq!(
        linear("|(std-product-of 2 '(1 2))|").as_deref(),
        Some("(2 4)")
    );
    assert_eq!(
        linear("|(std-outer '(1 2) '(10 20 30))|").as_deref(),
        Some("('(10 20 30) '(20 40 60))")
    );
    // An outer product has rank one, which is the whole of what it is for.
    assert_eq!(
        linear("|(std-rank (std-outer '(1 2) '(10 20 30)))|").as_deref(),
        Some("1")
    );
}

/// A monoid action: `0` is the identity of the right size, not a special case.
#[test]
fn a_matrix_power_counts_down_through_the_gate() {
    assert_eq!(
        linear("|(std-power-of '('(1 1) '(0 1)) 0)|").as_deref(),
        Some("('(1 0) '(0 1))")
    );
    assert_eq!(
        linear("|(std-power-of '('(1 1) '(0 1)) 5)|").as_deref(),
        Some("('(1 5) '(0 1))")
    );
    // The Fibonacci matrix, which is the reason anyone writes this one.
    assert_eq!(
        linear("|(std-power-of '('(1 1) '(1 0)) 10)|").as_deref(),
        Some("('(89 55) '(55 34))")
    );
}

// ── structure ──────────────────────────────────────────────────────────────

#[test]
fn structure_answers_the_questions_arrangement_asks() {
    assert_eq!(
        linear("|(std-transposed '('(1 2 3) '(4 5 6)))|").as_deref(),
        Some("('(1 4) '(2 5) '(3 6))")
    );
    assert_eq!(
        linear("|(std-adjoint '('(($ 1 i) 2) '(3 4)))|").as_deref(),
        Some("('(1-i 3) '(2 4))")
    );
    assert_eq!(
        linear("|(std-identity 2)|").as_deref(),
        Some("('(1 0) '(0 1))")
    );
    assert_eq!(
        linear("|(std-determinant '('(1 2) '(3 4)))|").as_deref(),
        Some("-2")
    );
    assert_eq!(
        linear("|(std-rank '('(1 2) '(2 4)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-inverse '('(1 2) '(3 4)))|").as_deref(),
        Some("('(-2 1) '(3/2 -1/2))")
    );
}

/// Take the first entry of the first row, drop that row and that column, and do
/// it again — dropping a column being the same thing with a reflection either
/// side of it.
#[test]
fn a_trace_walks_the_diagonal_by_taking_minors() {
    assert_eq!(linear("|(std-trace '('(5)))|").as_deref(), Some("5"));
    assert_eq!(
        linear("|(std-trace '('(1 2) '(3 4)))|").as_deref(),
        Some("5")
    );
    assert_eq!(
        linear("|(std-trace '('(1 2 3) '(4 5 6) '(7 8 10)))|").as_deref(),
        Some("16")
    );
    assert_eq!(linear("|(std-trace ([identity] 4))|").as_deref(), Some("4"));
}

#[test]
fn the_predicates_answer_zero_or_one_so_a_gate_reads_them() {
    assert_eq!(
        linear("|(std-singular '('(1 2) '(2 4)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-singular '('(1 2) '(3 4)))|").as_deref(),
        Some("0")
    );
    assert_eq!(
        linear("|(std-invertible '('(1 2) '(3 4)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-independent '('(1 2) '(2 4)))|").as_deref(),
        Some("0")
    );
    assert_eq!(
        linear("|(std-symmetric '('(1 2) '(2 1)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-symmetric '('(1 2) '(3 1)))|").as_deref(),
        Some("0")
    );
    assert_eq!(
        linear("|(std-hermitian '('(1 ($ 2 i)) '(($ 2 (^ i)) 1)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-orthonormal '('(0 -1) '(1 0)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-orthonormal '('(1 1) '(1 0)))|").as_deref(),
        Some("0")
    );
    // And a gate really does read one.
    assert_eq!(
        linear("|(% (std-invertible '('(1 2) '(3 4))) 1 0)|").as_deref(),
        Some("1")
    );
}

/// Eigenvalues are irrational in general and the plane will not invent one —
/// but whether a given number is one is a determinant, and that is exact.
#[test]
fn an_eigenvalue_can_be_tested_even_where_it_cannot_be_found() {
    // [[2 0] [0 3]] has eigenvalues 2 and 3, and nothing else.
    assert_eq!(
        linear("|(std-eigen-test '('(2 0) '(0 3)) 2)|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-eigen-test '('(2 0) '(0 3)) 3)|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-eigen-test '('(2 0) '(0 3)) 5)|").as_deref(),
        Some("0")
    );
    // A shear has one eigenvalue, repeated.
    assert_eq!(
        linear("|(std-eigen-test '('(1 1) '(0 1)) 1)|").as_deref(),
        Some("1")
    );
}

// ── systems ────────────────────────────────────────────────────────────────

#[test]
fn a_solved_system_is_exact_and_a_singular_one_says_so() {
    assert_eq!(
        linear("|(std-solved '('(2 1) '(1 3)) '(5 10))|").as_deref(),
        Some("(1 3)")
    );
    assert_eq!(
        linear("|(std-solved '('(1/3 1/5) '(1/7 1/11)) '(1 1))|").as_deref(),
        Some("(-63 110)")
    );
    assert_eq!(linear("|(std-solved '('(1 1) '(1 1)) '(1 2))|"), None);
}

/// The question `[solve]` cannot answer: a consistent system with a dependent
/// matrix has infinitely many solutions, which is a different fact from having
/// none.
#[test]
fn consistency_is_a_rank_and_not_a_solution() {
    // Dependent rows, and a target that agrees with them: solvable, not unique.
    assert_eq!(
        linear("(std-consistent '('(1 1) '(2 2)) '(3 6))").as_deref(),
        Some("1")
    );
    // The same matrix with a target that does not: no solution at all.
    assert_eq!(
        linear("(std-consistent '('(1 1) '(2 2)) '(3 7))").as_deref(),
        Some("0")
    );
    assert_eq!(
        linear("(= a (std-augmented '('(1 2) '(3 4)) '(9 9)) |([count] ([transpose] a))|)")
            .as_deref(),
        Some("3")
    );
}

/// An overdetermined system has no solution, and this is the nearest thing to
/// one — exactly, rather than whatever an elimination converged to.
#[test]
fn least_squares_fits_a_line_through_points_that_are_not_on_one() {
    // Fitting y = a + b·x through (0,1), (1,3), (2,4): the exact answer is
    // a = 7/6, b = 3/2.
    assert_eq!(
        linear("|(std-least-squares '('(1 0) '(1 1) '(1 2)) '(1 3 4))|").as_deref(),
        Some("(7/6 3/2)")
    );
    // Points that ARE on a line give that line back exactly.
    assert_eq!(
        linear("|(std-least-squares '('(1 0) '(1 1) '(1 2)) '(1 3 5))|").as_deref(),
        Some("(1 2)")
    );
}

// ── size and geometry ──────────────────────────────────────────────────────

#[test]
fn size_is_squared_where_it_has_to_be() {
    assert_eq!(linear("|(std-norm '(3 4))|").as_deref(), Some("25"));
    assert_eq!(linear("|(std-magnitude '(3 4))|").as_deref(), Some("5"));
    // The square root of two is not a rational number, and nothing here
    // pretends otherwise.
    assert_eq!(linear("|(std-magnitude '(1 1))|"), None);
    assert_eq!(linear("|(std-norm '(1 1))|").as_deref(), Some("2"));
    assert_eq!(
        linear("|(std-distance '(1 1) '(4 5))|").as_deref(),
        Some("5")
    );
    assert_eq!(
        linear("|(std-distance-squared '(1 1) '(2 3))|").as_deref(),
        Some("5")
    );
    assert_eq!(
        linear("|(std-unit-vector '(3 4))|").as_deref(),
        Some("(3/5 4/5)")
    );
}

#[test]
fn the_relations_between_two_vectors_are_all_exact() {
    assert_eq!(
        linear("|(std-perpendicular '(1 0) '(0 1))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-perpendicular '(1 1) '(0 1))|").as_deref(),
        Some("0")
    );
    assert_eq!(
        linear("|(std-parallel '(1 2) '(2 4))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-parallel '(1 2) '(2 5))|").as_deref(),
        Some("0")
    );
    assert_eq!(
        linear("|(std-projection '(3 4) '(1 0))|").as_deref(),
        Some("(3 0)")
    );
    assert_eq!(
        linear("|(std-rejection '(3 4) '(1 0))|").as_deref(),
        Some("(0 4)")
    );
    // The projection onto a direction that is not itself of size one, which is
    // where the exactness of the squared norm earns its keep.
    assert_eq!(
        linear("|(std-projection '(1 1) '(1 2))|").as_deref(),
        Some("(3/5 6/5)")
    );
    // Squared cosine: one for parallel, zero for perpendicular.
    assert_eq!(
        linear("|(std-cosine-squared '(1 2) '(2 4))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-cosine-squared '(1 0) '(0 5))|").as_deref(),
        Some("0")
    );
    assert_eq!(
        linear("|(std-cosine-squared '(1 0) '(1 1))|").as_deref(),
        Some("1/2")
    );
}

#[test]
fn three_dimensions_get_their_cross_product() {
    assert_eq!(
        linear("|(std-cross '(1 0 0) '(0 1 0))|").as_deref(),
        Some("(0 0 1)")
    );
    assert_eq!(
        linear("|(std-cross '(1 2 3) '(4 5 6))|").as_deref(),
        Some("(-3 6 -3)")
    );
    // Perpendicular to both, by construction.
    assert_eq!(
        linear("|(= u '(1 2 3) (= v '(4 5 6) (std-perpendicular (std-cross u v) u)))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-triple '(1 0 0) '(0 1 0) '(0 0 1))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-triple '(1 0 0) '(0 1 0) '(1 1 0))|").as_deref(),
        Some("0")
    );
    assert_eq!(
        linear("|(std-coplanar '(1 0 0) '(0 1 0) '(1 1 0))|").as_deref(),
        Some("1")
    );
}

// ── transforms ─────────────────────────────────────────────────────────────

/// A rotation by a named angle is not available and should not be: the cosine
/// of a rational angle is almost never rational. A rotation by a rational point
/// on the circle is exact, and there is one for every Pythagorean triple.
#[test]
fn the_transforms_of_the_plane_are_exact() {
    assert_eq!(
        linear("|(std-quarter-turn)|").as_deref(),
        Some("('(0 -1) '(1 0))")
    );
    // Four quarter turns is the identity, exactly.
    assert_eq!(
        linear("|(std-power-of (std-quarter-turn) 4)|").as_deref(),
        Some("('(1 0) '(0 1))")
    );
    // And one of them does to a vector what `i` does to a quantity.
    assert_eq!(
        linear("|(std-image (std-quarter-turn) '(1 0))|").as_deref(),
        Some("(0 1)")
    );
    assert_eq!(
        linear("|(std-image (std-reflection) '(3 4))|").as_deref(),
        Some("(3 -4)")
    );
    assert_eq!(
        linear("|(std-image (std-scaling 2 3) '(1 1))|").as_deref(),
        Some("(2 3)")
    );
    assert_eq!(
        linear("|(std-image (std-shear 2) '(1 1))|").as_deref(),
        Some("(3 1)")
    );
    // A rotation from a Pythagorean triple: orthonormal, determinant one, and
    // it preserves length exactly.
    assert_eq!(
        linear("|(std-orthonormal (std-rotation 3/5 4/5))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-determinant (std-rotation 3/5 4/5))|").as_deref(),
        Some("1")
    );
    assert_eq!(
        linear("|(std-norm (std-image (std-rotation 3/5 4/5) '(5 0)))|").as_deref(),
        Some("25")
    );
}

// ── the turn ───────────────────────────────────────────────────────────────

#[test]
fn the_turn_reaches_every_entry() {
    assert_eq!(
        linear("|(std-flat-of '(($ 1 i) 2))|").as_deref(),
        Some("(1 2)")
    );
    assert_eq!(
        linear("|(std-turned-of '(($ 1 i) 2))|").as_deref(),
        Some("(1 0)")
    );
    assert_eq!(
        linear("|(std-conjugate-of '(($ 1 i) 2))|").as_deref(),
        Some("(1-i 2)")
    );
}

// ── measurement ────────────────────────────────────────────────────────────

#[test]
fn a_program_can_average_and_centre_its_own_numbers() {
    assert_eq!(linear("|(std-ones 3)|").as_deref(), Some("(1 1 1)"));
    assert_eq!(linear("|(std-basis 3 2)|").as_deref(), Some("(0 1 0)"));
    assert_eq!(
        linear("|(std-mean-vector '('(1 2) '(3 4)))|").as_deref(),
        Some("(2 3)")
    );
    assert_eq!(
        linear("|(std-mean-vector '('(1 1) '(2 2) '(6 6)))|").as_deref(),
        Some("(3 3)")
    );
    assert_eq!(
        linear("|(std-centred-rows '('(1 2) '(3 4)))|").as_deref(),
        Some("('(-1 -1) '(1 1))")
    );
    assert_eq!(
        linear("|(std-weighted '(1/2 1/2) '('(2 4) '(6 8)))|").as_deref(),
        Some("(4 6)")
    );
    assert_eq!(
        linear("|(std-added-to-columns '('(1 2) '(3 4)) '(10 20))|").as_deref(),
        Some("('(11 12) '(23 24))")
    );
}

// ── the shipped example ────────────────────────────────────────────────────

/// `examples/linear.rebis` states a release policy in three weights and decides
/// on it. The example test proves it parses and calls names that exist; this
/// proves the policy decides what the file says it decides.
#[test]
fn the_shipped_example_decides_what_it_says_it_decides() {
    let policy = "((# std/linear)
      (~ policy () '|'(1/2 1/3 1/6)|)
      (~ shippable (tests latency size)
        '|(= t ,tests (= l ,latency (= s ,size
            (= score ([product] (policy) '(t l s)) ([more] score 4/5)))))|)
      (~ moments () '|'('(1 0) '(1 1) '(1 2) '(1 3))|)
      (~ improving (one two three four)
        '|(= a ,one (= b ,two (= c ,three (= d ,four
            (= fit (std-least-squares (moments) '(a b c d))
              ([more] (std-entry 2 fit) 0))))))|)
      ";
    let run = |call: &str| {
        let oracle = ScriptedOracle::answers(&[]);
        let mut record: Record = empty_record();
        let source = format!("{policy}{call})");
        orchestrate(&parse(&source).expect("parse"), &mut record, &oracle).output
    };
    // Three readings against three weights: 11/15, which is under four fifths.
    assert_eq!(run("(shippable 9/10 3/5 1/2)").as_deref(), Some("0"));
    assert_eq!(run("(shippable 19/20 9/10 4/5)").as_deref(), Some("1"));
    // And the trend across four measurements, fitted exactly.
    assert_eq!(run("(improving 1/2 3/5 7/10 4/5)").as_deref(), Some("1"));
    assert_eq!(run("(improving 4/5 7/10 3/5 1/2)").as_deref(), Some("0"));
    assert_eq!(
        run("|(std-least-squares (moments) '(1/2 3/5 7/10 4/5))|").as_deref(),
        Some("(1/2 1/10)")
    );
}
