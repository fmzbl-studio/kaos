//! `(_ f A B MAX)`'s runtime half: a declared macro whose answer exceeds
//! `MAX` characters declines (its answer becomes nothing) and the violation
//! is reported as `RuntimeDiagnostic::OverBudget`, rather than the answer
//! being silently truncated.

use rebis_lang::{orchestrate, parse, Oracle, Record, RuntimeDiagnostic};

struct ScriptedOracle {
    answer: &'static str,
}

impl Oracle for ScriptedOracle {
    fn fire(&self, _prompt: &str) -> Option<String> {
        Some(self.answer.to_string())
    }
}

#[test]
fn an_answer_over_the_declared_budget_declines_and_is_reported() {
    let expr = parse(
        r#"
          ((_ draft Topic Report 5)
           (~ draft (x) "d")
           (draft 1))
        "#,
    )
    .unwrap();
    let mut record = Record::from_texts::<&str>(&[]);
    let oracle = ScriptedOracle {
        answer: "this answer is much longer than five characters",
    };
    let result = orchestrate(&expr, &mut record, &oracle);
    assert_eq!(result.output, None, "an over-budget answer must decline");
    assert_eq!(result.diagnostics.len(), 1, "{:?}", result.diagnostics);
    match &result.diagnostics[0] {
        RuntimeDiagnostic::OverBudget {
            name,
            max_chars,
            actual_chars,
        } => {
            assert_eq!(name, "draft");
            assert_eq!(*max_chars, 5);
            assert_eq!(
                *actual_chars,
                "this answer is much longer than five characters"
                    .chars()
                    .count()
            );
        }
        other => panic!("expected OverBudget, got {other:?}"),
    }
}

#[test]
fn an_answer_within_the_declared_budget_is_untouched_and_silent() {
    let expr = parse(
        r#"
          ((_ draft Topic Report 50)
           (~ draft (x) "d")
           (draft 1))
        "#,
    )
    .unwrap();
    let mut record = Record::from_texts::<&str>(&[]);
    let oracle = ScriptedOracle { answer: "short" };
    let result = orchestrate(&expr, &mut record, &oracle);
    assert_eq!(result.output.as_deref(), Some("short"));
    assert_eq!(result.diagnostics, vec![]);
}

#[test]
fn a_declared_signature_with_no_fourth_operand_is_never_budget_checked() {
    // The existing (_ f A B) shape, unchanged: nothing about ordinary
    // declarations should start being length-checked just because the
    // fourth-operand shape now exists.
    let expr = parse(
        r#"
          ((_ draft Topic Report)
           (~ draft (x) "d")
           (draft 1))
        "#,
    )
    .unwrap();
    let mut record = Record::from_texts::<&str>(&[]);
    let oracle = ScriptedOracle {
        answer: "an answer of any length at all, however long, is fine here",
    };
    let result = orchestrate(&expr, &mut record, &oracle);
    assert_eq!(
        result.output.as_deref(),
        Some("an answer of any length at all, however long, is fine here")
    );
    assert_eq!(result.diagnostics, vec![]);
}

#[test]
fn a_fourth_operand_that_is_not_a_bare_unsigned_integer_is_refused_not_ignored() {
    // This test used to assert the opposite — that an unreadable ceiling
    // left the signature undeclared and the program ran on — by analogy
    // with `check_square`'s conservatism about an unrecognized product
    // domain. The analogy was wrong, and the difference is the whole
    // point of a declaration.
    //
    // Declining to *infer* something is conservative: the checker knows
    // less and says less. Declining to *read a ceiling the author wrote*
    // is not conservative, because the author already said what they
    // wanted and the program then runs with no ceiling at all. The author
    // sees an accepted program and believes a budget is being enforced;
    // nothing is. A contract that fails open is worse than no contract,
    // since it is the one thing here that can refuse a run.
    //
    // So a malformed budget is now a diagnostic, and — like every other
    // declaration violation — it refuses the run before firing anything.
    let expr = parse(
        r#"
          ((_ draft Topic Report NotANumber)
           (~ draft (x) "d")
           (draft 1))
        "#,
    )
    .unwrap();
    let mut record = Record::from_texts::<&str>(&[]);
    let oracle = ScriptedOracle {
        answer: "never reached: a program with a malformed declaration does not run",
    };
    let result = orchestrate(&expr, &mut record, &oracle);
    assert_eq!(result.output, None, "a refused program fires nothing");
    assert_eq!(result.diagnostics.len(), 1, "one problem, one diagnostic");
    let reported = format!("{:?}", result.diagnostics[0]);
    assert!(
        reported.contains("draft") && reported.contains("NotANumber"),
        "the diagnostic must name the declaration and the operand it could not \
         read, so the author can find it: {reported}"
    );
}
