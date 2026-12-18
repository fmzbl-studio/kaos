//! `tree`/`mandala` render a `(_ f A B [MAX])` declaration as the promise it
//! makes — real category-theory notation, one leaf line — rather than as an
//! anonymous call to a macro literally named `_` with its domain/codomain
//! drawn as ordinary child nodes.

use rebis_lang::{mandala, parse, tree};

#[test]
fn tree_draws_a_three_operand_declaration_as_one_labeled_leaf() {
    let expr = parse("(_ classify Incident Severity)").unwrap();
    let drawn = tree(&expr);
    assert!(
        drawn.contains("⊢ classify : Incident → Severity"),
        "{drawn}"
    );
    // A leaf: nothing about Incident/Severity drawn as a separate child node.
    assert!(!drawn.contains("◇ Incident"), "{drawn}");
    assert!(!drawn.contains("◇ Severity"), "{drawn}");
}

#[test]
fn tree_draws_the_fourth_operand_as_a_character_budget() {
    let expr = parse("(_ headline Report Summary 80)").unwrap();
    let drawn = tree(&expr);
    assert!(
        drawn.contains("⊢ headline : Report → Summary  (≤ 80 chars)"),
        "{drawn}"
    );
}

#[test]
fn tree_draws_a_tagged_product_declaration_in_real_notation() {
    let expr = parse("(_ classify Incident ([Escalation] Severity Owner))").unwrap();
    let drawn = tree(&expr);
    assert!(
        drawn.contains("⊢ classify : Incident → Escalation⟨Severity, Owner⟩"),
        "{drawn}"
    );
}

#[test]
fn a_declaration_whose_shape_is_not_recognized_falls_back_plainly() {
    // Neither three nor a parseable four operands: `collect_signatures`
    // leaves this undeclared entirely, and the tree matches that — an
    // anonymous call, not a guessed-at label.
    let expr = parse("(_ classify Incident Severity NotANumber)").unwrap();
    let drawn = tree(&expr);
    assert!(drawn.contains("@ call _"), "{drawn}");
    assert!(!drawn.contains('⊢'), "{drawn}");
}

#[test]
fn an_ordinary_call_named_something_else_is_unaffected() {
    let expr = parse(r#"(~ classify (x) "c") (classify "disk full")"#).unwrap();
    let drawn = tree(&expr);
    assert!(drawn.contains("@ call classify"), "{drawn}");
}

#[test]
fn mandala_draws_a_declaration_as_one_bracketed_promise() {
    let expr = parse("(_ classify Incident Severity)").unwrap();
    let drawn = mandala(&expr);
    assert!(
        drawn.contains("⊢[classify : Incident → Severity]"),
        "{drawn}"
    );
    assert!(!drawn.contains("inputs for [classify]"), "{drawn}");
}
