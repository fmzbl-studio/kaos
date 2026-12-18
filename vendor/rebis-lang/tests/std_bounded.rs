//! `std-bounded`/`std-bounded-retry` (`std/assurance.rebis`): a caller-supplied
//! reviser is retried, using only a free `[length]` comparison to decide
//! whether another round is needed, until the answer actually fits.

use rebis_lang::{
    orchestrate_with_limits, parse, ModuleName, ModuleResolver, Oracle, Record, RuntimeLimits,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Answers by call order: the draft and the first revision both come back
/// over budget; the second revision finally fits — proving the loop actually
/// iterates more than once, not just a single check-then-branch.
struct ScriptedOracle {
    calls: AtomicUsize,
    prompts: Mutex<Vec<String>>,
}

impl Oracle for ScriptedOracle {
    fn fire(&self, prompt: &str) -> Option<String> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        self.prompts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(prompt.to_string());
        match n {
            0 => Some("x".repeat(500)),
            1 => Some("y".repeat(120)),
            _ => Some("short".to_string()),
        }
    }
}

/// Answers whatever is asked with something over budget once, then short.
struct FirstTooLongThenShort(AtomicUsize);

impl Oracle for FirstTooLongThenShort {
    fn fire(&self, _prompt: &str) -> Option<String> {
        let n = self.0.fetch_add(1, Ordering::SeqCst);
        Some(if n == 0 {
            "x".repeat(500)
        } else {
            "short".to_string()
        })
    }
}

struct NoModules;

impl ModuleResolver for NoModules {
    fn resolve(&self, _module: &ModuleName) -> Result<Option<String>, String> {
        Ok(None)
    }
}

const SOURCE: &str = r#"
(
  (# std/assurance)
  (~ draft () "draft-task: write a short poem about the sea.")
  (~ shorten (text) (-> text "Rewrite this to fit the limit."))
  (std-bounded draft shorten 50)
)
"#;

#[test]
fn a_draft_over_budget_is_retried_until_it_actually_fits() {
    let expr = parse(SOURCE).expect("parse");
    let oracle = ScriptedOracle {
        calls: AtomicUsize::new(0),
        prompts: Mutex::new(Vec::new()),
    };
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate_with_limits(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );

    assert_eq!(run.diagnostics, vec![]);
    assert_eq!(run.output.as_deref(), Some("short"));
    // Exactly three: the original draft, plus one revision per over-budget
    // round — no wasted calls spent on the length check itself, since
    // `[length]` is free.
    assert_eq!(oracle.calls.load(Ordering::SeqCst), 3);
}

#[test]
fn a_draft_already_within_budget_is_never_revised() {
    struct OneShotOracle(AtomicUsize);
    impl Oracle for OneShotOracle {
        fn fire(&self, _prompt: &str) -> Option<String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Some("short".to_string())
        }
    }
    let expr = parse(SOURCE).expect("parse");
    let oracle = OneShotOracle(AtomicUsize::new(0));
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate_with_limits(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );

    assert_eq!(run.diagnostics, vec![]);
    assert_eq!(run.output.as_deref(), Some("short"));
    assert_eq!(oracle.0.load(Ordering::SeqCst), 1, "reviser must not fire");
}

#[test]
fn std_bounded_retry_takes_over_from_a_draft_someone_else_already_fired() {
    // A quoted string is always a live prompt (firing it is what produces
    // its value), so "an existing draft already in hand" has to mean the
    // answer to some earlier call, not a literal — `existing-draft` is that
    // earlier call, and it is deliberately the one over budget so this test
    // still proves `std-bounded-retry` adds exactly one firing to reach a
    // within-budget answer, not zero and not two.
    let source = r#"
      (
        (# std/assurance)
        (~ existing-draft () "already produced elsewhere, but too long")
        (~ shorten (text) (-> text "Rewrite this to fit the limit."))
        (= previous (existing-draft) (std-bounded-retry shorten 50 previous))
      )
    "#;

    let expr = parse(source).expect("parse");
    let oracle = FirstTooLongThenShort(AtomicUsize::new(0));
    let mut record = Record::from_texts::<&str>(&[]);
    let run = orchestrate_with_limits(
        &expr,
        &mut record,
        &oracle,
        &NoModules,
        RuntimeLimits::standard(),
        &mut |_| {},
    );

    assert_eq!(run.diagnostics, vec![]);
    assert_eq!(run.output.as_deref(), Some("short"));
    // `existing-draft` (call 0, 500 chars, over budget) plus exactly one
    // revision (call 1, "short" — under budget) — proving the retry loop
    // costs nothing beyond the revision itself when handed an already-fired
    // draft, not a second, redundant draft firing.
    assert_eq!(oracle.0.load(Ordering::SeqCst), 2, "one revision only");
}
