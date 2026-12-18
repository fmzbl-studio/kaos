use kaos_core::math_expert::{
    HistoryDisposition, HistoryUse, MathExpert, Task, Verification, VerificationRequest, Verifier,
};

#[test]
fn independent_practice_shrinks_without_changing_active_math() {
    let history = "Practice: solve x + 1 = 2. Answer: x = 1.\n".repeat(1500);
    let task = Task {
        problem: "Solve α² = 4 over ℝ.",
        definitions: "α is a real number.",
        assumptions: "Do not assume α ≥ 0.",
        derivation: "(α - 2)(α + 2) = 0",
        history: &history,
        history_use: HistoryUse::IndependentPractice,
    };
    let prepared = MathExpert::default().prepare(task);
    assert_eq!(prepared.history_disposition, HistoryDisposition::Compressed);
    assert!(prepared.history.len() <= 8192);
    assert_eq!(prepared.problem, task.problem);
    assert_eq!(prepared.definitions, task.definitions);
    assert_eq!(prepared.assumptions, task.assumptions);
    assert_eq!(prepared.derivation, task.derivation);
    assert_eq!(prepared.original_history_bytes, history.len());
    assert_eq!(prepared.projected_history_bytes, prepared.history.len());
    assert_eq!(history.matches("Practice:").count(), 1500);
}

#[test]
fn unknown_dependencies_are_never_truncated_even_over_budget() {
    let history = "Earlier lemma: let n be odd.\n".repeat(2000);
    let prepared = MathExpert { practice_bytes: 1 }.prepare(Task {
        problem: "Use the earlier lemma.",
        history: &history,
        ..Task::default()
    });
    assert_eq!(prepared.history, history);
    assert_eq!(prepared.history_disposition, HistoryDisposition::Retained);
}

#[test]
fn zero_budget_and_fitting_history_remain_exact() {
    for budget in [0, 8192] {
        let prepared = MathExpert {
            practice_bytes: budget,
        }
        .prepare(Task {
            history: "λ = 2\n",
            history_use: HistoryUse::IndependentPractice,
            ..Task::default()
        });
        assert_eq!(prepared.history, "λ = 2\n");
        assert_eq!(prepared.history_disposition, HistoryDisposition::Retained);
    }
}

struct Check;
impl Verifier for Check {
    fn check(&self, request: &VerificationRequest<'_>) -> Result<Verification, String> {
        assert_eq!(request.task.history, "Original lemma, supplied verbatim.");
        let number: i64 = request
            .candidate_answer
            .parse()
            .map_err(|_| "not an integer")?;
        Ok(if number * number == 4 {
            Verification::Passed("Substitution: x² = 4".into())
        } else {
            Verification::Failed("Substitution: x² != 4".into())
        })
    }
}

#[test]
fn verification_distinguishes_unrun_success_failure_and_backend_error() {
    let expert = MathExpert::default();
    let mut request = VerificationRequest {
        task: Task {
            problem: "Find a root of x² = 4.",
            history: "Original lemma, supplied verbatim.",
            ..Task::default()
        },
        candidate_answer: "2",
        check: "Substitute the candidate into x² = 4.",
    };
    assert_eq!(expert.verify(&request, None), Verification::NotRun);
    assert!(matches!(
        expert.verify(&request, Some(&Check)),
        Verification::Passed(_)
    ));
    request.candidate_answer = "3";
    assert!(matches!(
        expert.verify(&request, Some(&Check)),
        Verification::Failed(_)
    ));
    request.candidate_answer = "unknown";
    assert_eq!(
        expert.verify(&request, Some(&Check)),
        Verification::Inconclusive("not an integer".into())
    );
}
