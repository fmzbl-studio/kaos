//! Property tests for the type checker: laws that must hold for *every*
//! program, checked against many generated ones rather than against the
//! handful a person thought to write down.
//!
//! Unit tests say "this program reports this diagnostic." These say
//! things like "the identity is neutral in cost, whatever it is composed
//! with" and "solving does not depend on the order definitions were
//! written in" — the claims `docs/CATEGORY.md` and the paper actually
//! make, checked as claims rather than as examples.
//!
//! Deterministic on purpose: a fixed seed, a linear congruential
//! generator, and no external dependency. A failure here reproduces
//! exactly, which is worth more than fresh randomness on every run.

use rebis_lang::{parse, solve, typecheck};
use std::fmt::Write as _;

fn categorical(source: &str) -> String {
    let expression = parse(source).unwrap_or_else(|e| panic!("{source}: {e}"));
    assert!(
        typecheck(&expression).is_empty(),
        "{source}: {:?}",
        typecheck(&expression)
    );
    let normal = rebis_lang::normalize_categorical(&expression)
        .unwrap_or_else(|e| panic!("{source}: {}", e.message));
    assert_eq!(rebis_lang::normalize_categorical(&normal).unwrap(), normal);
    assert_eq!(solve(&expression).program_cost, rebis_lang::Cost::FREE);
    rebis_lang::format(&normal)
}

#[test]
fn categorical_products_functions_and_marks_compute_without_an_oracle() {
    let programs = [
        r#"(__ $ (.:: (.: x $ x) "answer"))"#,
        r#"(__ $ (.< 0 ([Pair] "answer" (.))))"#,
        r#"(__ $ (.>> (* Kept "answer")))"#,
        r#"(__ $ (.:: (.:: (.: x $ (.: y $ x)) "answer") "ignored"))"#,
        r#"(__ $ (.:: (.: x $ (.:: (.: x $ x) "answer")) "shadowed"))"#,
    ];
    for source in programs {
        assert_eq!(categorical(source), r#"(__ $ "answer")"#);
    }
    assert_eq!(categorical("(__ 1 (.))"), "(__ 1 (.))");
}

#[test]
fn categorical_sums_check_every_tag_and_reduce_only_the_selected_branch() {
    let source = r#"(__ $ (.. (.> (.. (* Left $) (* Right 1)) Left "answer")
        ([Right] u "other") ([Left] x x)))"#;
    assert_eq!(categorical(source), r#"(__ $ "answer")"#);
    for source in [
        r#"(__ $ (.. (.> (.. (* Left $) (* Right 1)) Left "x") ([Left] x x)))"#,
        r#"(__ $ (.. (.> (.. (* Left $)) Left "x") ([Left] x x) ([Left] x x)))"#,
        r#"(__ $ (.. (.> (.. (* Left $)) Left "x") ([Right] x x)))"#,
        r#"(__ $ (.. (.> (.. (* Left $) (* Right 1)) Left "x") ([Left] x x) ([Right] x x)))"#,
        "(__ (.. (* Left $)) (.> (.. (* Left $)) Left (.)))",
        r#"(__ (.. (* Left $)) (.> (.. (* Left $)) Right "x"))"#,
    ] {
        let expr = parse(source).unwrap();
        assert!(!typecheck(&expr).is_empty(), "{source}");
        assert!(
            rebis_lang::normalize_categorical(&expr).is_err(),
            "{source}"
        );
    }
}

#[test]
fn categorical_type_errors_cannot_be_hidden_as_fresh_unknowns() {
    for source in [
        "(__ A missing)",
        "(__ A (host-function))",
        "(__ 0 (.))",
        r#"(__ (? A) "x")"#,
        r#"(__ $ (.:: (.: x 1 "x") "wrong"))"#,
        r#"(__ $ (.< 2 ([Pair] "x" (.))))"#,
        r#"(__ $ (.0 $ "inhabited"))"#,
        r#"(__ $ (-> "model" "calls"))"#,
        "(__ 1 (.< 0))",
        "(__ 1 (.: x 1 x))",
        "(__ 1 (.:: (.) (.)))",
    ] {
        let expr = parse(source).unwrap();
        assert!(!typecheck(&expr).is_empty(), "{source}");
        assert!(
            rebis_lang::normalize_categorical(&expr).is_err(),
            "{source}"
        );
    }
    assert!(parse("(~ __ (x) x)").is_err());
    assert!(parse(r#"(= __ "x" __)"#).is_err());
}

#[test]
fn categorical_beta_eta_alpha_and_uniqueness_have_checked_certificates() {
    for source in [
        r#"(__ $ (.:: (.: x $ x) "a") "a" (..))"#,
        "(__ (-> A A) (.: x A x) (.: y A y) (.))",
        "(__ (-> (-> A B) (-> A B)) (.: f (-> A B) (.: x A (.:: f x))) (.: f (-> A B) f) (..))",
        "(__ (-> ([Pair] A B) ([Pair] A B)) (.: p ([Pair] A B) ([Pair] (.< 0 p) (.< 1 p))) (.: p ([Pair] A B) p) (..))",
        "(__ (-> (* Tag A) (* Tag A)) (.: x (* Tag A) (* Tag (.>> x))) (.: x (* Tag A) x) (..))",
        "(__ (-> 1 1) (.: x 1 x) (.: x 1 (.)) (. (..)))",
        r#"(__ (-> 0 $) (.: z 0 (.0 $ z)) (.: z 0 "anything") (. (..)))"#,
        r#"(__ $ "a" (.:: (.: x $ x) "a") (.< (..)))"#,
        r#"(__ $ (.:: (.: x $ x) "a") "a" (.> "a" (..) (.)))"#,
        r#"(__ ([Pair] $ 1) ([Pair] (.:: (.: x $ x) "a") (.)) ([Pair] "a" (.)) (. (..) (.)))"#,
    ] {
        assert_eq!(categorical(source), "(__ 1 (.))", "{source}");
    }
}

#[test]
fn coproduct_universal_property_holds_in_an_arbitrary_context() {
    let sum = "(.. (* L A) (* R B))";
    let source = format!(
        "(__ (-> {sum} (-> (-> {sum} C) C))
        (.: z {sum} (.: f (-> {sum} C) (.:: f z)))
        (.: z {sum} (.: f (-> {sum} C)
            (.. z ([L] x (.:: f (.> {sum} L x)))
                  ([R] y (.:: f (.> {sum} R y))))))
        (. (. (..))))"
    );
    assert_eq!(categorical(&source), "(__ 1 (.))");
}

#[test]
fn false_equations_and_forged_proofs_are_refused() {
    for source in [
        r#"(__ $ "left" "right" (.))"#,
        r#"(__ $ "left" "right" (..))"#,
        r#"(__ $ "left" "right" (.< (..)))"#,
        r#"(__ $ "left" "right" (.> "left" (.) (..)))"#,
        r#"(__ $ "left" "right" (. (..)))"#,
        "(__ (-> A A) (.: x A x) (.: x A x) (unverified))",
        r#"(__ (-> $ $) (.: x $ "left") (.: x $ "right") (. (..)))"#,
    ] {
        let expr = parse(source).unwrap();
        assert!(!typecheck(&expr).is_empty(), "{source}");
        assert!(rebis_lang::normalize_categorical(&expr).is_err());
    }
}

#[test]
fn categorical_composition_satisfies_identity_and_associativity() {
    let source = "(__ (-> (-> A B) (-> (-> B C) (-> (-> C D) (-> A D))))
      (.: f (-> A B) (.: g (-> B C) (.: h (-> C D) (.: x A
        (.:: (.: z B (.:: h (.:: g z))) (.:: f x))))))
      (.: f (-> A B) (.: g (-> B C) (.: h (-> C D) (.: x A
        (.:: h (.:: (.: z A (.:: g (.:: f z))) x)))))) (..))";
    assert_eq!(categorical(source), "(__ 1 (.))");
    let source = "(__ (-> (-> A B) (-> A B))
        (.: f (-> A B) (.: x A (.:: (.: y B y) (.:: f (.:: (.: z A z) x)))))
        (.: f (-> A B) f) (..))";
    assert_eq!(categorical(source), "(__ 1 (.))");
}

#[test]
fn categorical_runtime_is_pure_and_rejects_bad_terms_before_any_effect() {
    struct NoCalls;
    impl rebis_lang::Oracle for NoCalls {
        fn fire(&self, _: &str) -> Option<String> {
            panic!("a categorical term fired a model")
        }
    }
    let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
    let expr = parse(r#"(__ $ (.:: (.: x $ x) "answer"))"#).unwrap();
    let result = rebis_lang::orchestrate(&expr, &mut record, &NoCalls);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.output.as_deref(), Some(r#"(__ $ "answer")"#));
    assert!(record.is_empty());
    let expr = parse(r#""must not run" (__ 0 (.))"#).unwrap();
    let result = rebis_lang::orchestrate(&expr, &mut record, &NoCalls);
    assert!(!result.diagnostics.is_empty());
}

#[test]
fn categorical_aliases_have_the_same_meaning_in_checking_and_execution() {
    struct NoCalls;
    impl rebis_lang::Oracle for NoCalls {
        fn fire(&self, _: &str) -> Option<String> {
            panic!("pure core called an oracle")
        }
    }
    let source = r#"(_ S (.. (* L $) (* R 1)))
        (__ $ (.. (.> S L "answer") ([L] x x) ([R] x "other")))"#;
    let expr = parse(source).unwrap();
    assert!(typecheck(&expr).is_empty(), "{:?}", typecheck(&expr));
    let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
    let result = rebis_lang::orchestrate(&expr, &mut record, &NoCalls);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.output.as_deref(), Some(r#"(__ $ "answer")"#));
}

#[test]
fn categorical_closed_terms_are_isolated_from_host_macro_substitution() {
    struct NoCalls;
    impl rebis_lang::Oracle for NoCalls {
        fn fire(&self, _: &str) -> Option<String> {
            panic!("closed categorical data fired a model")
        }
    }
    for (source, object) in [
        (r#"(~ f (x) (__ (-> $ $) (.: x $ x))) (f "collision")"#, "$"),
        (r#"(~ f (A) (__ (-> A A) (.: x A x))) (f "collision")"#, "A"),
        (
            r#"(~ f (x) '(__ (-> $ $) (.: x $ x))) (f "collision")"#,
            "$",
        ),
        (
            r#"(~ f (x) (= A '(.) (__ (-> A A) (.: x A x)))) (f "collision")"#,
            "A",
        ),
    ] {
        let expr = parse(source).unwrap();
        assert!(
            typecheck(&expr).is_empty(),
            "{source}: {:?}",
            typecheck(&expr)
        );
        let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
        let result = rebis_lang::orchestrate(&expr, &mut record, &NoCalls);
        assert!(
            result.diagnostics.is_empty(),
            "{source}: {:?}",
            result.diagnostics
        );
        let output = result.value.unwrap();
        assert_eq!(
            output.render(),
            categorical(&format!("(__ (-> {object} {object}) (.: x {object} x))")),
            "{source}"
        );
    }
}

#[test]
fn categorical_product_labels_round_trip_like_sum_labels() {
    for tag in ["plain", "two words", "a]b", "a\"b", "a\\b", "", "λ"] {
        let label = rebis_lang::format(&rebis_lang::Expr::Prompt(tag.into()));
        let source = format!(r#"(__ ([{label}] $) ([{label}] "payload"))"#);
        let normal = categorical(&source);
        let expected = format!("(__ $ (.< 0 {normal}))");
        assert_eq!(categorical(&expected), r#"(__ $ "payload")"#);
    }
}

#[test]
fn categorical_work_limit_counts_expanded_types_as_well_as_term_nodes() {
    let mut source = "(_ T0 A)\n".to_string();
    for i in 1..=10 {
        writeln!(source, "(_ T{i} ([Pair] T{} T{}))", i - 1, i - 1).unwrap();
    }
    write!(
        source,
        "(__ (-> T10 T10) (.: x T10 (.< 0 ([Many] {}))))",
        "x ".repeat(100)
    )
    .unwrap();
    let expr = parse(&source).unwrap();
    let diagnostics = typecheck(&expr);
    assert!(
        diagnostics.iter().any(|d| d.message.contains("limit")),
        "{diagnostics:?}"
    );

    // A type with few nodes can still expand to a large allocation when a
    // short alias repeats a long object name.
    let mut source = format!("(_ T0 {})\n", "A".repeat(4096));
    for i in 1..=8 {
        writeln!(source, "(_ T{i} ([Pair] T{} T{}))", i - 1, i - 1).unwrap();
    }
    let diagnostics = typecheck(&parse(&source).unwrap());
    assert!(
        diagnostics.iter().any(|d| d.message.contains("limit")),
        "{diagnostics:?}"
    );
}

#[test]
fn categorical_computation_and_certificates_agree_with_finite_function_tables() {
    // All four functions on a two-element set, represented independently as
    // truth tables. Expected composition is ordinary table lookup, with no
    // substitution, rewriting, or calls to the categorical implementation.
    let sum = "(.. (* L 1) (* R 1))";
    let arrow = format!("(-> {sum} {sum})");
    let values = [format!("(.> {sum} L (.))"), format!("(.> {sum} R (.))")];
    let tables = [[0, 0], [0, 1], [1, 0], [1, 1]];
    let functions = tables.map(|[l, r]| {
        format!(
            "(.: b {sum} (.. b ([L] u {}) ([R] u {})))",
            values[l], values[r]
        )
    });
    let normal_values = values
        .each_ref()
        .map(|v| categorical(&format!("(__ {sum} {v})")));
    for (i, f) in functions.iter().enumerate() {
        for (j, g) in functions.iter().enumerate() {
            for (input, value) in values.iter().enumerate() {
                // Put the functions through wrapper and product elimination
                // and apply them under three nested binders before reduction.
                let program = format!(
                    "(__ {sum} (.:: (.:: (.::
                      (.: f {arrow} (.: g {arrow} (.: x {sum} (.:: f (.:: g x)))))
                      (.>> (* F {f}))) (.< 0 ([P] {g} (.)))) {value}))"
                );
                assert_eq!(
                    categorical(&program),
                    normal_values[tables[i][tables[j][input]]]
                );
            }
            let equation = format!("(__ {arrow} (.:: (.: f {arrow} f) {f}) {g} (..))");
            let checked = rebis_lang::check_categorical(&parse(&equation).unwrap());
            assert_eq!(checked.is_ok(), tables[i] == tables[j], "{equation}");
        }
    }
}

#[test]
fn categorical_reduction_exhaustion_is_an_error_not_a_proof() {
    let mut term = "f".to_string();
    for _ in 0..12 {
        term = format!("(.:: (.: g (-> A A) (.: x A (.:: g (.:: g x)))) {term})");
    }
    let expr = parse(&format!(
        "(__ (-> (-> A A) (-> A A)) (.: f (-> A A) {term}))"
    ))
    .unwrap();
    assert!(rebis_lang::check_categorical(&expr).is_ok());
    let error = rebis_lang::normalize_categorical(&expr).unwrap_err();
    assert!(error.message.contains("limit"), "{}", error.message);
}

#[test]
fn symbolic_types_cover_units_sums_products_arrows_and_generics() {
    let source = "(_ f (-> ([Pair] (? A) 1) (.. (* Right (? A)) (* Left 0))) (? A) * 3)";
    let solved = solve(&parse(source).unwrap());
    assert!(solved.diagnostics.is_empty(), "{:?}", solved.diagnostics);
    let signature = &solved.types["f"];
    let rendered = format!(
        "(_ g {} {})",
        signature.domain.to_rebis(),
        signature.codomain.to_rebis()
    );
    assert!(rendered.is_ascii());
    let reread = rebis_lang::signatures(&parse(&rendered).unwrap());
    assert_eq!(reread["g"].domain, signature.domain);
    assert_eq!(reread["g"].codomain, signature.codomain);
    assert_eq!(signature.max_chars, None);
    assert_eq!(signature.max_fires, Some(3));
    assert_eq!(
        rebis_lang::signatures(&parse("(_ f 0 (..))").unwrap())["f"].domain,
        rebis_lang::signatures(&parse("(_ f 0 (..))").unwrap())["f"].codomain
    );
}

#[test]
fn quoted_tags_round_trip_and_morphism_values_do_not_constrain_routed_input() {
    let source = r#"(_ f A (.. (* "left branch" A) (* "quote\"tag" B)))"#;
    let first = rebis_lang::signatures(&parse(source).unwrap());
    let written = first["f"].codomain.to_rebis();
    let second = rebis_lang::signatures(&parse(&format!("(_ f A {written})")).unwrap());
    assert_eq!(first, second);
    let source = "(_ g A B) (_ f X (-> A B)) (~ f () g)";
    assert!(typecheck(&parse(source).unwrap()).is_empty());
}

#[test]
fn tagged_sums_are_order_independent_but_payloads_still_matter() {
    for consumed in ["(.. (* Right B) (* Left A))", "(.. (* Left A) (* Right B))"] {
        let source = format!("(_ f X (.. (* Left A) (* Right B))) (_ g {consumed} Y) (-> (f) (g))");
        assert!(typecheck(&parse(&source).unwrap()).is_empty(), "{source}");
        let bad = source.replace("(* Right B)", "(* Right C)");
        // Change just the producer so the consumer keeps its own payload.
        let bad = bad.replacen("(* Right C)", "(* Right B)", 1);
        assert!(!typecheck(&parse(&bad).unwrap()).is_empty(), "{bad}");
    }
}

#[test]
fn invalid_aliases_and_duplicate_variant_tags_fail_closed() {
    for source in [
        "(_ Broken (unknown A))",
        "(_ Broken (.. (* X A) (* X B)))",
        "(_ f A (.. (* X A) (* X A)))",
        "(_ Bad (? A B))",
        "(_ 1 A)",
        "(_ A ([P] X)) (_ B ([P] X Y))",
    ] {
        assert!(!typecheck(&parse(source).unwrap()).is_empty(), "{source}");
    }
}

#[test]
fn alias_expansion_is_bounded_independently_of_source_nesting() {
    let mut source = "(_ A0 X)\n".to_string();
    for index in 1..=30 {
        writeln!(source, "(_ A{index} ([P] A{} A{}))", index - 1, index - 1).unwrap();
    }
    assert!(!typecheck(&parse(&source).unwrap()).is_empty());
}

#[test]
fn definitions_must_satisfy_both_ends_and_every_declared_parameter_use() {
    for source in [
        "(_ f A B) (~ f () (.))",
        "(_ helper X B) (_ f A B) (~ f () (helper))",
        "(_ helper Number Number) (_ f (? A) (? A)) (~ f (x) (helper x))",
        "(_ helper Number Number) (_ f Text Number) (~ f (x) (helper x))",
        "(_ f ([Args] (-> Number Number) Text) Number) (~ f (worker x) (worker x))",
        "(_ f ([Args] (-> ([Pair] Number Text) Number) Text Number) Number) (~ f (worker x y) '(,worker ,x ,y))",
    ] {
        assert!(!typecheck(&parse(source).unwrap()).is_empty(), "{source}");
    }
    assert!(typecheck(&parse("(_ f (? A) (? A)) (~ f () (.))").unwrap()).is_empty());
}

#[test]
fn recursive_groups_cannot_be_instantiated_before_their_constraints_are_solved() {
    let definitions = [
        "(~ f (x) ((need-number (g x)) (need-text (g x))))",
        "(~ g (x) (f x))",
    ];
    for order in [0, 1] {
        let source = format!(
            "(_ need-number Number Number) (_ need-text Text Text) {} {}",
            definitions[order],
            definitions[1 - order]
        );
        assert!(!typecheck(&parse(&source).unwrap()).is_empty(), "{source}");
    }
}

#[test]
fn cost_order_is_componentwise_and_composition_distributes_over_choice() {
    use rebis_lang::Cost;
    let a = Cost {
        fires: 1,
        weight: 8,
    };
    let b = Cost {
        fires: 2,
        weight: 2,
    };
    assert_eq!(a.partial_cmp(&b), None);
    assert!(a.choose(b) <= a && a.choose(b) <= b);
    assert_eq!(a.choose(Cost::MAX), a);
    assert_eq!(a.then(Cost::FREE), a);
    for c in [
        Cost::FREE,
        a,
        b,
        Cost {
            fires: u32::MAX,
            weight: u32::MAX,
        },
    ] {
        assert_eq!(a.choose(b).then(c), a.then(c).choose(b.then(c)));
        assert_eq!(c.then(a.choose(b)), c.then(a).choose(c.then(b)));
    }
}

#[test]
fn interpolation_and_numeric_data_do_not_create_fictitious_model_costs() {
    for source in [
        "|\"42\"|",
        "(&: \"local-file\")",
        "(= xs '(a b) ($ xs xs))",
        "(_ f A B * 0) (~ f () |\"42\"|)",
    ] {
        let solved = solve(&parse(source).unwrap());
        assert!(
            solved.diagnostics.is_empty(),
            "{source}: {:?}",
            solved.diagnostics
        );
        assert_eq!(solved.program_cost.fires, 0, "{source}");
    }
}

/// A tiny deterministic generator, so a failing case is always the same
/// failing case.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // Numerical Recipes' LCG constants.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

/// One expression from a grammar every member of which parses. Depth is
/// bounded so generation terminates; `leaves` counts prompts so a caller
/// can predict costs independently of the checker.
fn expression(rng: &mut Rng, depth: u32, leaves: &mut u32) -> String {
    if depth == 0 {
        if rng.below(3) == 0 {
            return "(.)".to_string();
        }
        *leaves += 1;
        return format!("\"p{}\"", rng.below(1000));
    }
    match rng.below(7) {
        0 => {
            *leaves += 1;
            format!("\"p{}\"", rng.below(1000))
        }
        1 => "(.)".to_string(),
        2 => format!(
            "(-> {} {})",
            expression(rng, depth - 1, leaves),
            expression(rng, depth - 1, leaves)
        ),
        3 => format!(
            "([judge] {} {})",
            expression(rng, depth - 1, leaves),
            expression(rng, depth - 1, leaves)
        ),
        4 => format!(
            "(% {} {} {})",
            expression(rng, depth - 1, leaves),
            expression(rng, depth - 1, leaves),
            expression(rng, depth - 1, leaves)
        ),
        5 => format!(
            "($ {} {})",
            expression(rng, depth - 1, leaves),
            expression(rng, depth - 1, leaves)
        ),
        _ => {
            // `below(4)` is 0..4, so the index is in range on any target.
            let level =
                ["low", "medium", "high", "max"][usize::try_from(rng.below(4)).unwrap_or(0)];
            format!("(: {level} {})", expression(rng, depth - 1, leaves))
        }
    }
}

fn generated(seed: u64, count: usize, depth: u32) -> Vec<String> {
    let mut rng = Rng(seed);
    (0..count)
        .map(|_| {
            let mut leaves = 0;
            expression(&mut rng, depth, &mut leaves)
        })
        .collect()
}

#[test]
fn the_checker_never_panics_on_anything_that_parses() {
    for source in generated(0x5EED_5EED, 600, 4) {
        let Ok(expr) = parse(&source) else { continue };
        // Both entry points, since `typecheck` is the enforced one and
        // `solve` is what the CLI and the mandala read.
        let _ = typecheck(&expr);
        let _ = solve(&expr);
    }
}

#[test]
fn an_undeclared_program_is_never_refused() {
    // The central promise of an opt-in checker: a program that declares
    // nothing pays nothing and is refused for nothing. If this ever
    // fails, every untyped Rebis program in existence broke.
    for source in generated(0x00C0_FFEE, 600, 4) {
        let Ok(expr) = parse(&source) else { continue };
        let diagnostics = typecheck(&expr);
        assert!(
            diagnostics.is_empty(),
            "an untyped program was refused:\n{source}\n{diagnostics:?}"
        );
    }
}

#[test]
fn composition_sums_cost_and_the_identity_is_neutral() {
    // `(-> a b)` costs `cost(a) + cost(b)`, and `(-> a .)` costs exactly
    // what `a` costs — the enrichment's unit law, checked as a law.
    for source in generated(0xBEEF_BEEF, 300, 3) {
        let Ok(alone) = parse(&source) else { continue };
        let alone = solve(&alone).program_cost;

        let composed = format!("(-> {source} {source})");
        let Ok(composed) = parse(&composed) else {
            continue;
        };
        let composed = solve(&composed).program_cost;
        assert_eq!(composed.fires, alone.fires * 2, "{source}");
        assert_eq!(composed.weight, alone.weight * 2, "{source}");

        for framed in [format!("(-> {source} (.))"), format!("(-> (.) {source})")] {
            let Ok(framed) = parse(&framed) else { continue };
            let framed = solve(&framed).program_cost;
            assert_eq!(framed.fires, alone.fires, "identity changed cost: {source}");
            assert_eq!(
                framed.weight, alone.weight,
                "identity changed cost: {source}"
            );
        }
    }
}

#[test]
fn a_coproduct_never_costs_more_than_the_product_of_the_same_branches() {
    // The paper's central asymmetry, as an inequality that must hold for
    // every pair of branches: choosing between two things cannot cost
    // more than doing both of them.
    let mut rng = Rng(0x0D06_0D06);
    for _ in 0..300 {
        let mut leaves = 0;
        let yes = expression(&mut rng, 3, &mut leaves);
        let no = expression(&mut rng, 3, &mut leaves);

        let product = format!("([judge] {yes} {no})");
        let coproduct = format!("(% (.) {yes} {no})");
        let (Ok(product), Ok(coproduct)) = (parse(&product), parse(&coproduct)) else {
            continue;
        };
        let product = solve(&product).program_cost;
        let coproduct = solve(&coproduct).program_cost;
        assert!(
            coproduct.fires <= product.fires && coproduct.weight <= product.weight,
            "a coproduct cost more than the product of the same branches:\n\
             yes = {yes}\nno = {no}\n{coproduct:?} vs {product:?}"
        );
    }
}

#[test]
fn a_higher_effort_rung_never_costs_less() {
    // Weighting must be monotone in the ladder, or a budget could be
    // satisfied by asking for MORE deliberation.
    for source in generated(0x11FE_11FE, 200, 3) {
        let mut previous = 0;
        for rung in ["low", "medium", "high", "max"] {
            let wrapped = format!("(: {rung} {source})");
            let Ok(wrapped) = parse(&wrapped) else {
                continue;
            };
            let weight = solve(&wrapped).program_cost.weight;
            assert!(
                weight >= previous,
                "{rung} cost less than the rung below it: {source}"
            );
            previous = weight;
        }
    }
}

#[test]
fn solving_does_not_depend_on_the_order_definitions_were_written_in() {
    // The dependency-ordering property, stated as a property. Every
    // rotation of the same four definitions must solve to the same
    // signatures — a single-pass checker fails this, which is exactly why
    // the solver orders callees before callers.
    let definitions = [
        "(_ g Verdict Report)",
        "(~ g (x) '(-> ,x \"g\"))",
        "(~ f (x) '(g ,x))",
        "(~ h (x) '(f ,x))",
    ];
    let mut expected: Option<Vec<String>> = None;
    for rotation in 0..definitions.len() {
        let ordered: Vec<&str> = (0..definitions.len())
            .map(|i| definitions[(i + rotation) % definitions.len()])
            .collect();
        let source = format!("({})", ordered.join(" "));
        let expr = parse(&source).unwrap_or_else(|e| panic!("{source}: {e}"));
        let solved = solve(&expr);
        assert!(
            solved.diagnostics.is_empty(),
            "{source}: {:?}",
            solved.diagnostics
        );

        let signatures: Vec<String> = solved
            .types
            .keys()
            .filter_map(|name| solved.label(name))
            .collect();
        match &expected {
            None => expected = Some(signatures),
            Some(first) => assert_eq!(
                first, &signatures,
                "rotation {rotation} solved differently:\n{source}"
            ),
        }
    }
}

#[test]
fn a_transparent_alias_never_changes_what_is_reported() {
    // Naming a type must be presentation, not semantics: introducing an
    // alias and using it everywhere the written-out type appeared has to
    // leave the diagnostics identical.
    let expanded = r#"
      ((_ produce Report (* Coded ([Case] Narrative Term)))
       (_ consume (* Coded ([Case] Narrative Term)) Verdict)
       (~ produce (r) '(-> ,r "p")) (~ consume (c) '(-> ,c "c"))
       (-> (produce 1) (consume 2)))
    "#;
    let aliased = r#"
      ((_ CodedCase (* Coded ([Case] Narrative Term)))
       (_ produce Report CodedCase)
       (_ consume CodedCase Verdict)
       (~ produce (r) '(-> ,r "p")) (~ consume (c) '(-> ,c "c"))
       (-> (produce 1) (consume 2)))
    "#;
    for source in [expanded, aliased] {
        let expr = parse(source).unwrap();
        assert!(typecheck(&expr).is_empty(), "{source}");
    }

    // And a genuine mismatch stays a mismatch, either way it is written:
    // once with the type spelled out, once behind a second alias.
    let broken_expanded = expanded.replace(
        "(_ consume (* Coded ([Case] Narrative Term)) Verdict)",
        "(_ consume (* Scored ([Case] Narrative Term)) Verdict)",
    );
    let broken_aliased = aliased
        .replace(
            "(_ CodedCase (* Coded ([Case] Narrative Term)))",
            "(_ CodedCase (* Coded ([Case] Narrative Term)))\n       \
             (_ ScoredCase (* Scored ([Case] Narrative Term)))",
        )
        .replace(
            "(_ consume CodedCase Verdict)",
            "(_ consume ScoredCase Verdict)",
        );
    for source in [broken_expanded, broken_aliased] {
        let expr = parse(&source).unwrap();
        assert_eq!(typecheck(&expr).len(), 1, "{source}");
    }
}

#[test]
fn every_diagnostic_names_both_sides_and_points_somewhere() {
    // A diagnostic that does not say what was expected, what was found,
    // and where to read more is not a diagnostic a person can act on.
    let broken = [
        r#"((_ f A B) (_ g X C) (~ f (x) "f") (~ g (x) "g") (-> (f 1) (g 2)))"#,
        r#"((_ m ([pair] A B) X) ([m] "one"))"#,
        r#"((_ y X V) (_ n Y V) (~ y (x) '"y") (~ n (x) '"n") (~ h (v) '(% ,v (y v) (n v))))"#,
        "((_ f X ([P] A B)) (_ g ([P] A B C) Y))",
        r#"((_ L (* W L)) (_ f L V) (~ f (x) "f"))"#,
        r#"((_ p A B * 1) (~ p (x) '([j] "a" "b" "c")))"#,
    ];
    for source in broken {
        let expr = parse(source).unwrap_or_else(|e| panic!("{source}: {e}"));
        let diagnostics = typecheck(&expr);
        assert!(!diagnostics.is_empty(), "expected a diagnostic: {source}");
        for diagnostic in &diagnostics {
            assert!(
                diagnostic.message.contains("docs/CATEGORY.md"),
                "diagnostic points nowhere: {}",
                diagnostic.message
            );
            assert!(
                diagnostic.message.len() > 60,
                "diagnostic too terse to act on: {}",
                diagnostic.message
            );
        }
    }
}
